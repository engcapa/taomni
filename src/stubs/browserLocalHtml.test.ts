import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  browserLocalPreviewAdapter, createLocalHtmlPage, createHtmlResourceLoader,
  releaseAllLocalHtmlPages, releaseBrowserLocalHtmlTab,
} from "./browserLocalHtml";

const files = vi.hoisted(() => new Map<string, Uint8Array>());
vi.mock("./localVfs", () => ({
  parentOf: (path: string) => path.slice(0, path.lastIndexOf("/")),
  vfsReadBytes: vi.fn(async (path: string) => {
    const bytes = files.get(path);
    if (!bytes) throw new Error("Not found");
    return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength);
  }),
}));
const put = (path: string, source: string) => files.set(path, new TextEncoder().encode(source));
function decoded(uri: string): string {
  return new TextDecoder().decode(Uint8Array.from(atob(uri.slice(uri.indexOf(",") + 1)), (character) => character.charCodeAt(0)));
}
function blobText(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => { const reader = new FileReader(); reader.onload = () => resolve(String(reader.result)); reader.onerror = reject; reader.readAsText(blob); });
}

beforeEach(() => { files.clear(); releaseAllLocalHtmlPages(); vi.clearAllMocks(); });
afterEach(() => { releaseAllLocalHtmlPages(); vi.restoreAllMocks(); });

describe("opaque browser HTML VFS resources", () => {
  it("embeds CSS/images as data rather than origin-bound subresource blobs", async () => {
    put("/docs/assets/app.css", "#local-resource {color:rgb(12, 34, 56)}");
    files.set("/docs/assets/pixel.png", new Uint8Array([137, 80, 78, 71]));
    const loader = createHtmlResourceLoader("/docs");
    const css = await loader.asset("assets/app.css");
    const image = await loader.asset("assets/pixel.png");
    expect(css).toMatch(/^data:text\/css;base64,/);
    expect(decoded(css!)).toContain("rgb(12, 34, 56)");
    expect(image).toBe("data:image/png;base64,iVBORw==");
    expect(css).not.toContain("blob:");
    expect(image).not.toContain("blob:");
  });

  it("recursively resolves stylesheet imports, child-relative images and fonts without losing embedded child assets", async () => {
    put("/docs/assets/app.css", '@import "styles/theme.css" screen; main{background:url("images/bg.png")}');
    put("/docs/assets/styles/theme.css", '@import "second.css"; @font-face{font-family:qa;src:url("../fonts/font.woff2")}');
    put("/docs/assets/styles/second.css", '.child{color:rgb(12,34,56);background:url("../images/bg.png")}');
    files.set("/docs/assets/images/bg.png", new Uint8Array([137, 80, 78, 71]));
    files.set("/docs/assets/fonts/font.woff2", new Uint8Array([119, 79, 70, 50]));
    const css = decoded((await createHtmlResourceLoader("/docs").asset("assets/app.css"))!);
    expect(css).toContain("@media screen{");
    expect(css).toContain("rgb(12,34,56)");
    expect(css).toContain('url("data:font/woff2;base64,d09GMg==")');
    expect(css.match(/data:image\/png;base64,iVBORw==/g)).toHaveLength(2);
    expect(css).not.toContain("@import");
    expect(css).not.toContain("blob:");
  });

  it("breaks CSS import cycles and blocks remote/unknown/out-of-root resources", async () => {
    put("/docs/assets/app.css", '@import "app.css"; @import "https://tracker.invalid/theme.css"; body{color:red;background:url(https://tracker.invalid/pixel)}');
    put("/secret.css", "body{color:blue}");
    const loader = createHtmlResourceLoader("/docs");
    const css = decoded((await loader.asset("assets/app.css"))!);
    expect(css).toContain("color:red");
    expect(css).toContain('url("data:,")');
    expect(css).not.toMatch(/tracker|@import/);
    for (const path of ["../secret.css", "assets/../../secret.css", "https://tracker.invalid/pixel", "data:text/css,bad", "blob:http://localhost/parent", "file:///secret.css", "assets/unknown.bin"]) {
      expect(await loader.asset(path)).toBeNull();
    }
  });

  it("keeps local gradient references, rewrites inline CSS resources and refuses escaped URLs", async () => {
    files.set("/docs/pixel.png", new Uint8Array([1, 2]));
    const loader = createHtmlResourceLoader("/docs");
    expect(await loader.rewriteCss("fill:url(#gradient);background:url(pixel.png)")).toBe('fill:url("#gradient");background:url("data:image/png;base64,AQI=")');
    expect(await loader.rewriteCss(String.raw`background:u\72l(https://tracker.invalid)`)).toBe("");
  });

  it("returns only known local JavaScript text for nonce-inline insertion and bounds allocation", async () => {
    put("/docs/assets/app.js", 'console.log("LOCAL_JS_OK");');
    files.set("/docs/huge.png", new Uint8Array(8 * 1024 * 1024 + 1));
    const loader = createHtmlResourceLoader("/docs");
    expect(await loader.script("assets/app.js")).toContain("LOCAL_JS_OK");
    expect(await loader.asset("assets/app.js")).toBeNull();
    expect(await loader.script("https://tracker.invalid/app.js")).toBeNull();
    expect(await loader.asset("huge.png")).toBeNull();
  });
});

describe("browser-mode local HTML preview adapter", () => {
  async function openDocument(options: { allowScripts?: boolean; allowNetwork?: boolean } = {}, path = "/preview/report.html") {
    let blob: Blob | undefined;
    vi.spyOn(URL, "createObjectURL").mockImplementation((value) => { blob = value as Blob; return "blob:http://localhost/html-root"; });
    const result = await createLocalHtmlPage("/preview", path, {
      allowScripts: options.allowScripts ?? true,
      allowNetwork: options.allowNetwork ?? false,
      proxyMode: "custom",
    });
    expect(blob).toBeDefined();
    return { result, document: new DOMParser().parseFromString(await blobText(blob!), "text/html") };
  }

  it("publishes only the root HTML blob; embeds local CSS/image and nonce-inline JS without weakening opaque-frame CSP", async () => {
    files.set("/preview/report.html", new TextEncoder().encode('<!doctype html><link rel="stylesheet" href="assets/app.css"><h1>Report</h1><img src="assets/pixel.png"><script src="assets/app.js"></script><script src="https://tracker.invalid/app.js"></script>'));
    files.set("/preview/assets/app.css", new TextEncoder().encode("h1{color:rgb(12,34,56)}"));
    files.set("/preview/assets/pixel.png", new Uint8Array([137, 80, 78, 71]));
    files.set("/preview/assets/app.js", new TextEncoder().encode('console.log("LOCAL_JS_OK");'));
    const { document } = await openDocument();
    expect(URL.createObjectURL).toHaveBeenCalledTimes(1);
    expect(document.querySelector("link")?.getAttribute("href")).toMatch(/^data:text\/css;base64,/);
    expect(document.querySelector("img")?.getAttribute("src")).toBe("data:image/png;base64,iVBORw==");
    const script = Array.from(document.scripts).find((element) => element.textContent?.includes("LOCAL_JS_OK"));
    expect(script?.hasAttribute("src")).toBe(false);
    expect(script?.getAttribute("nonce")).toBeTruthy();
    expect(document.querySelector("[src^='https:'],[src^='blob:'],[href^='blob:']")).toBeNull();
    const policy = document.querySelector("meta[http-equiv='Content-Security-Policy']")?.getAttribute("content");
    expect(policy).toContain("style-src 'unsafe-inline' data:");
    expect(policy).toContain("img-src data:");
    expect(policy).toContain("connect-src 'none'");
    expect(policy).not.toMatch(/script-src[^;]*(?:data:|blob:|https?:)/);
    // The bridge keeps the legacy token form and message protocol used by QA fixtures.
    expect(document.scripts[0].textContent).toContain("taomni-html-preview");
    expect(document.scripts[0].textContent).toMatch(/const token = ["'][^"']+["']/);
  });

  it("keeps author scripts/events removed when disabled and network opt-in never permits direct browser requests", async () => {
    files.set("/preview/report.html", new TextEncoder().encode('<body onload="alert(1)"><script>alert(1)</script><img src="https://tracker.invalid/pixel"><script src="assets/app.js"></script></body>'));
    files.set("/preview/assets/app.js", new TextEncoder().encode('console.log("AUTHOR_JS");'));
    const { document } = await openDocument({ allowScripts: false, allowNetwork: true });
    expect(document.querySelector("[onload],[src^='https:']")).toBeNull();
    expect(Array.from(document.scripts).some((script) => script.textContent?.includes("AUTHOR_JS") || script.textContent?.includes("alert(1)"))).toBe(false);
    expect(document.scripts).toHaveLength(1);
    const policy = document.querySelector("meta")?.getAttribute("content");
    expect(policy).toMatch(/script-src 'nonce-[^']+'/);
    const nonce = policy?.match(/script-src 'nonce-([^']+)'/)?.[1];
    expect(document.scripts[0].getAttribute("nonce")).toBe(nonce);
    expect(document.scripts[0].textContent).toContain("Local sandbox ready");
    expect(policy).toContain("connect-src 'none'");
    expect(policy).not.toContain("http:");
    expect(policy).not.toContain("https:");
  });

  it("serializes the trusted bridge nonce even when a detached-document nonce property does not reflect", async () => {
    const descriptor = Object.getOwnPropertyDescriptor(HTMLScriptElement.prototype, "nonce");
    Object.defineProperty(HTMLScriptElement.prototype, "nonce", { configurable: true, get: () => "", set: () => undefined });
    try {
      files.set("/preview/report.html", new TextEncoder().encode('<a href="https://example.invalid">External</a><script>window.AUTHOR_SCRIPT=true</script>'));
      const { document } = await openDocument({ allowScripts: false });
      const policy = document.querySelector("meta")?.getAttribute("content");
      const nonce = policy?.match(/script-src 'nonce-([^']+)'/)?.[1];
      expect(nonce).toBeTruthy();
      expect(document.scripts).toHaveLength(1);
      expect(document.scripts[0].getAttribute("nonce")).toBe(nonce);
      expect(document.scripts[0].textContent).toContain("taomni-html-preview");
      expect(document.documentElement.outerHTML).not.toContain("AUTHOR_SCRIPT");
      expect(policy).not.toContain("unsafe-inline' blob:");
    } finally {
      if (descriptor) Object.defineProperty(HTMLScriptElement.prototype, "nonce", descriptor);
      else delete (HTMLScriptElement.prototype as unknown as { nonce?: string }).nonce;
    }
  });

  it("allocates one blob per preview, revokes it on replacement/close and returns a fresh token with the new generation", async () => {
    const created: string[] = [];
    const revoked: string[] = [];
    let counter = 0;
    vi.spyOn(URL, "createObjectURL").mockImplementation(() => { const url = `blob:http://localhost/preview-${++counter}`; created.push(url); return url; });
    vi.spyOn(URL, "revokeObjectURL").mockImplementation((url) => { revoked.push(url); });
    files.set("/preview/report.html", new TextEncoder().encode("<h1>One</h1>"));
    const input = { tabId: "tab-1", path: "/preview/report.html", name: "report.html", source: "local", allowScripts: true, allowNetwork: false, proxyMode: "app" as const, documentGeneration: 1 };
    const first = await browserLocalPreviewAdapter.open(input);
    expect(first).toMatchObject({ allowNetwork: false, proxyMode: "app" });
    expect(first.url).toBe("blob:http://localhost/preview-1");
    // Reload/network toggle for the same tab invalidates the old token and URL.
    const second = await browserLocalPreviewAdapter.open({ ...input, allowNetwork: true, documentGeneration: 2 });
    expect(second.token).not.toBe(first.token);
    expect(revoked).toEqual([first.url]);
    releaseBrowserLocalHtmlTab("tab-1");
    expect(revoked).toEqual([first.url, second.url]);
    // An unknown tab release is a no-op.
    releaseBrowserLocalHtmlTab("missing");
    expect(revoked).toHaveLength(2);
  });

  it("rejects non-HTML or unreadable files through the adapter without creating object URLs", async () => {
    const create = vi.spyOn(URL, "createObjectURL");
    await expect(browserLocalPreviewAdapter.open({ tabId: "t", path: "/preview/missing.html", name: "missing.html", source: "local", allowScripts: true, allowNetwork: false, proxyMode: "app", documentGeneration: 1 })).rejects.toThrow("Not found");
    expect(create).not.toHaveBeenCalled();
  });
});
