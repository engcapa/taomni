import { afterEach, describe, expect, it, vi } from "vitest";
import { convertWithHost } from "../frontend/nativeConversion.js";
import {
  fallbackAttempt, initialMediaAttempt, mediaSeekTarget, nativePlaybackFormat, openMediaResource,
  useNativeWebKitPlayback, preparationFallback,
  shouldRetryAsBlob,
} from "../frontend/mediaResource.js";

vi.mock("../frontend/nativeConversion.js", () => ({ convertWithHost: vi.fn() }));

afterEach(() => vi.unstubAllGlobals());

describe("the TaOffice media resource", () => {
  it("tries the WebView directly when available and prepares unsupported Matroska containers", () => {
    expect(initialMediaAttempt("mkv", () => "maybe")).toBe("stream");
    expect(initialMediaAttempt("mkv", () => "")).toBe("compatible");
    expect(initialMediaAttempt("mp4", () => "")).toBe("stream");
  });

  it("uses one native fallback after stream or Matroska compatibility and prefers a supported output codec", () => {
    for (const extension of ["avi", "flv", "wmv", "rm", "rmvb"]) {
      expect(initialMediaAttempt(extension, () => "probably")).toBe("native");
    }
    expect(fallbackAttempt("mkv", "stream", true, "http://127.0.0.1/media")).toBe("compatible");
    expect(fallbackAttempt("mkv", "compatible", true, "blob:prepared")).toBe("native");
    expect(fallbackAttempt("mp4", "stream", true, "http://127.0.0.1/media")).toBe("blob");
    expect(fallbackAttempt("mp4", "blob", true, "blob:prepared")).toBe("native");
    expect(fallbackAttempt("mp4", "blob", false, "blob:prepared")).toBeNull();
    expect(fallbackAttempt("avi", "native", true, "blob:prepared")).toBeNull();
    expect(nativePlaybackFormat((type) => type.includes("avc1."))).toBe("mp4");
    expect(nativePlaybackFormat((type) => type.includes("vp8"))).toBe("webm");
  });

  it("prefers H.264/AAC when a WebView advertises both outputs, including partial MIME support", () => {
    expect(nativePlaybackFormat(() => true)).toBe("mp4");
    expect(nativePlaybackFormat((type) => type === "video/mp4" || type.includes("vp8"))).toBe("mp4");
    expect(nativePlaybackFormat((type) => type.includes("vp8"))).toBe("webm");
  });

  it("prepares WebM before playback in macOS WKWebView while preserving browser and other native paths", () => {
    const webkit = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Version/18.6 Safari/605.1.15";
    expect(useNativeWebKitPlayback(true, webkit)).toBe(true);
    expect(useNativeWebKitPlayback(false, webkit)).toBe(false);
    expect(useNativeWebKitPlayback(true, webkit + " Chrome/134.0.0.0")).toBe(false);
    expect(useNativeWebKitPlayback(true, "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15")).toBe(false);
    expect(initialMediaAttempt("webm", () => "probably", true)).toBe("native");
    expect(initialMediaAttempt("webm", () => "probably", false)).toBe("stream");
    expect(initialMediaAttempt("mkv", () => "probably", true)).toBe("compatible");
    expect(initialMediaAttempt("mp4", () => "probably", true)).toBe("stream");
  });

  it("explains legacy playback in preview without reading or opening a native job", async () => {
    const source = { read: vi.fn(), openMedia: vi.fn() };
    await expect(openMediaResource(source, "video/x-msvideo", "native", undefined, undefined, undefined, false))
      .rejects.toThrow("requires the Taomni desktop app");
    expect(source.read).not.toHaveBeenCalled();
    expect(source.openMedia).not.toHaveBeenCalled();
  });

  it("retains scoped streaming for oversized WKWebView WebM without hiding denied or failed preparation", () => {
    vi.stubGlobal("navigator", { userAgent: "Macintosh AppleWebKit/605.1.15" });
    const oversized = new Error("too_large: Document exceeds 32 MiB");
    expect(preparationFallback("webm", "native", true, oversized)).toBe("stream");
    expect(preparationFallback("webm", "native", true, oversized.message)).toBe("stream");
    for (const error of [new Error("permission_denied"), new Error("decoder failed"), new DOMException("cancelled", "AbortError")]) {
      expect(preparationFallback("webm", "native", true, error)).toBeNull();
    }
    expect(preparationFallback("webm", "native", false, oversized)).toBeNull();
    expect(preparationFallback("webm", "blob", true, oversized)).toBeNull();
    expect(preparationFallback("avi", "native", true, oversized)).toBeNull();
    expect(preparationFallback("mkv", "compatible", true, new Error("demux failed"))).toBe("native");
    vi.stubGlobal("navigator", { userAgent: "Windows AppleWebKit/537.36 Chrome/134.0.0.0" });
    expect(preparationFallback("webm", "native", true, oversized)).toBeNull();
  });

  it("prepares compatible Matroska with the signed host on WKWebView and releases its MP4 URL", async () => {
    vi.stubGlobal("navigator", { userAgent: "Macintosh AppleWebKit/605.1.15" });
    vi.stubGlobal("document", { createElement: () => ({ canPlayType: () => "probably" }) });
    const createObjectURL = vi.fn(() => "blob:mp4");
    const revokeObjectURL = vi.fn();
    vi.stubGlobal("URL", { createObjectURL, revokeObjectURL });
    const original = new Blob(["source"]);
    const output = new Blob(["prepared"], { type: "video/mp4" });
    vi.mocked(convertWithHost).mockResolvedValue(output);
    const source = { read: vi.fn(async () => original), openMedia: vi.fn() };
    const api = { invoke: vi.fn() };
    const { signal } = new AbortController();
    const progress = vi.fn();
    const resource = await openMediaResource(source, "video/x-matroska", "compatible", signal, progress, api, true);
    expect(convertWithHost).toHaveBeenLastCalledWith(api, original, { container: "mp4", start: 0 }, signal, progress);
    expect(createObjectURL).toHaveBeenCalledWith(output);
    expect(source.openMedia).not.toHaveBeenCalled();
    resource.close();
    expect(revokeObjectURL).toHaveBeenCalledWith("blob:mp4");
  });
  it("bounds keyboard seeks to the available duration", () => {
    expect(mediaSeekTarget(0, 12, "ArrowRight")).toBe(5);
    expect(mediaSeekTarget(11, 12, "ArrowRight")).toBe(12);
    expect(mediaSeekTarget(1, 12, "ArrowLeft")).toBe(0);
    expect(mediaSeekTarget(1, Infinity, "ArrowRight")).toBeNull();
    expect(mediaSeekTarget(1, 12, "ArrowDown")).toBeNull();
  });

  it("uses the host stream lease and retries a rejected stream only once", async () => {
    const lease = { url: "http://127.0.0.1:3333/media/example", close: vi.fn() };
    const source = { openMedia: vi.fn().mockResolvedValue(lease), read: vi.fn() };
    await expect(openMediaResource(source, "audio/wav", "stream")).resolves.toBe(lease);
    expect(source.openMedia).toHaveBeenCalledOnce();
    expect(source.read).not.toHaveBeenCalled();
    expect(shouldRetryAsBlob("stream", lease.url)).toBe(true);
    expect(shouldRetryAsBlob("stream", "blob:preview")).toBe(false);
    expect(shouldRetryAsBlob("blob", "blob:document")).toBe(false);
  });

  it("uses one scoped read for the fallback and revokes the blob on close", async () => {
    const createObjectURL = vi.fn().mockReturnValue("blob:sample");
    const revokeObjectURL = vi.fn();
    vi.stubGlobal("URL", { createObjectURL, revokeObjectURL });
    const bytes = new Blob(["data"], { type: "application/octet-stream" });
    const source = { read: vi.fn().mockResolvedValue(bytes), openMedia: vi.fn() };
    const resource = await openMediaResource(source, "audio/wav", "blob");
    expect(resource.url).toBe("blob:sample");
    expect(source.read).toHaveBeenCalledOnce();
    expect(source.openMedia).not.toHaveBeenCalled();
    expect(createObjectURL.mock.calls[0][0]).toMatchObject({ type: "audio/wav", size: 4 });
    resource.close();
    expect(revokeObjectURL).toHaveBeenCalledWith("blob:sample");
  });

  it("preserves a denied or oversized read as a user-visible failure", async () => {
    const denied = new Error("too_large: Document exceeds 32 MiB");
    await expect(openMediaResource({ read: () => Promise.reject(denied) }, "audio/wav", "blob"))
      .rejects.toBe(denied);
  });
});
