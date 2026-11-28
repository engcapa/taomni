import { compatibleMedia } from "./containerPlayback.js";
import { outputFormats } from "./conversion.js";
import { convertWithHost } from "./nativeConversion.js";

const legacy = new Set(["avi", "flv", "wmv", "rm", "rmvb"]);

export function nativePlaybackFormat(canPlay) {
  // WKWebView can advertise VP8/Opus and read its metadata yet fail when seeking.
  // Prefer the platform MP4 pipeline for prepared playback, retaining WebM when
  // H.264/AAC is unavailable. Export choices are independent of this preference.
  return ["mp4", "webm"].find((name) => canPlay(outputFormats[name].playback) || canPlay(outputFormats[name].mime))
    ?? "webm";
}

export function useNativeWebKitPlayback(canNative, userAgent = navigator.userAgent) {
  return canNative && /Macintosh|Mac OS X/.test(userAgent) && /AppleWebKit\//.test(userAgent)
    && !/Chrome\/|Chromium\/|Edg\//.test(userAgent);
}

export async function openMediaResource(source, mime, attempt, signal, onProgress, api, canNative) {
  if (attempt === "stream") return source.openMedia(mime);
  if (attempt === "native" && !canNative) {
    throw new Error("Legacy media conversion requires the Taomni desktop app.");
  }

  // The host enforces the document read limit and current module permission.
  const data = await source.read();
  signal?.throwIfAborted();
  const canPlay = (type) => document.createElement("video").canPlayType(type) !== "";
  let file;
  if (attempt === "compatible" && !useNativeWebKitPlayback(canNative)) {
    file = await compatibleMedia(data, canPlay, signal, onProgress);
  } else if (attempt === "native" || attempt === "compatible") {
    file = await convertWithHost(api, data, { container: nativePlaybackFormat(canPlay), start: 0 }, signal, onProgress);
  } else {
    file = new Blob([data], { type: mime });
  }
  signal?.throwIfAborted();
  const url = URL.createObjectURL(file);
  return { url, file, close: () => URL.revokeObjectURL(url) };
}

export function shouldRetryAsBlob(attempt, url) {
  return attempt === "stream" && !url.startsWith("blob:");
}

export function initialMediaAttempt(extension, canPlay, nativeWebKit = false) {
  if (legacy.has(extension)) return "native";
  if (nativeWebKit && extension === "webm") return "native";
  if (nativeWebKit && extension === "mkv") return "compatible";
  return extension === "mkv" && !canPlay("video/x-matroska") ? "compatible" : "stream";
}

export function preparationFallback(extension, attempt, canNative, error) {
  if (attempt === "compatible" && canNative) return "native";
  // Proactive WKWebView preparation must preserve the streaming path for files
  // above the scoped read budget. Permission, decoder and cancellation errors
  // remain visible; they are not reasons to acquire a different resource.
  const message = error?.message || String(error);
  return attempt === "native" && extension === "webm" && useNativeWebKitPlayback(canNative)
    && message.startsWith("too_large:") ? "stream" : null;
}

export function fallbackAttempt(extension, attempt, canNative, url) {
  if (attempt === "native") return null;
  if (extension === "mkv" && (attempt === "stream" || attempt === "blob")) return "compatible";
  if (legacy.has(extension)) return null;
  if (url && shouldRetryAsBlob(attempt, url)) return "blob";
  return canNative ? "native" : null;
}

export function mediaSeekTarget(currentTime, duration, key) {
  if (!Number.isFinite(currentTime) || !Number.isFinite(duration) || duration < 0) return null;
  if (key === "ArrowLeft") return Math.max(0, currentTime - 5);
  if (key === "ArrowRight") return Math.min(duration, currentTime + 5);
  return null;
}
