import { create } from "zustand";
import { documentPathKey, pathContainedInRoot } from "./openFile/pathIdentity";

export const MARKDOWN_EXTENSION_RE = /\.(md|markdown|mdown)$/i;
const CONTROL_CHAR_RE = /[\u0000-\u001f\u007f]/;
const SCHEME_RE = /^[a-z][\w+.-]*:/i;
const ALLOWED_EXTERNAL_RE = /^(?:https?:|mailto:)/i;
const WINDOWS_DRIVE_RE = /^[a-z]:/i;

export function isMarkdownFilePath(path: string): boolean {
  return MARKDOWN_EXTENSION_RE.test(path);
}

export function stripMarkdownExtension(name: string): string {
  return name.replace(MARKDOWN_EXTENSION_RE, "");
}

export type ParsedMarkdownHref =
  | { kind: "anchor"; fragment: string }
  | { kind: "external"; href: string }
  | { kind: "relative"; file: string; fragment: string; isMarkdown: boolean }
  | { kind: "invalid"; reason: string; malformedEncoding?: boolean };

export function parseMarkdownHref(href: string): ParsedMarkdownHref {
  const raw = href.trim();
  if (!raw) return { kind: "invalid", reason: "Empty link target" };
  if (CONTROL_CHAR_RE.test(raw)) {
    return { kind: "invalid", reason: "Link contains invalid control characters" };
  }
  if (SCHEME_RE.test(raw)) {
    if (ALLOWED_EXTERNAL_RE.test(raw)) {
      return { kind: "external", href: raw };
    }
    return { kind: "invalid", reason: "Unsupported link protocol" };
  }
  if (raw.startsWith("/") || raw.startsWith("\\")) {
    return { kind: "invalid", reason: "Absolute link path is not allowed" };
  }

  const hash = raw.indexOf("#");
  const rawPath = (hash < 0 ? raw : raw.slice(0, hash)).split("?")[0];
  const rawFragment = hash < 0 ? "" : raw.slice(hash + 1);

  let decodedPath: string;
  try {
    decodedPath = decodeURIComponent(rawPath);
  } catch {
    return {
      kind: "invalid",
      reason: "Invalid percent-encoding in link path",
      malformedEncoding: true,
    };
  }

  let decodedFragment: string;
  try {
    decodedFragment = rawFragment ? decodeURIComponent(rawFragment) : "";
  } catch {
    return {
      kind: "invalid",
      reason: "Invalid percent-encoding in link fragment",
      malformedEncoding: true,
    };
  }

  if (CONTROL_CHAR_RE.test(decodedPath) || CONTROL_CHAR_RE.test(decodedFragment)) {
    return { kind: "invalid", reason: "Link contains invalid control characters" };
  }

  const file = decodedPath.replace(/\\/g, "/");
  if (!file) {
    if (hash < 0) return { kind: "invalid", reason: "Empty link target" };
    return { kind: "anchor", fragment: decodedFragment };
  }

  if (
    file.startsWith("/")
    || WINDOWS_DRIVE_RE.test(file)
    || SCHEME_RE.test(file)
  ) {
    return { kind: "invalid", reason: "Absolute or cross-root link path is not allowed" };
  }

  for (const segment of file.split("/")) {
    if (segment.includes(":")) {
      return { kind: "invalid", reason: "Invalid path segment in link" };
    }
  }

  return {
    kind: "relative",
    file,
    fragment: decodedFragment,
    isMarkdown: isMarkdownFilePath(file),
  };
}

export function markdownLink(href: string) {
  const parsed = parseMarkdownHref(href);
  if (parsed.kind === "anchor") return { file: "", fragment: parsed.fragment };
  if (parsed.kind === "relative" && parsed.isMarkdown) {
    return { file: parsed.file, fragment: parsed.fragment };
  }
  if (parsed.kind === "invalid" && parsed.malformedEncoding) {
    throw new Error(parsed.reason);
  }
  return null;
}

interface ParsedRootPath {
  rootPrefix: string;
  segments: string[];
  caseInsensitive: boolean;
}

function splitPinnedRoot(input: string): ParsedRootPath {
  const normalized = input.replace(/\\/g, "/");
  // Long-path UNC: //?/UNC/server/share/...
  const longUnc = /^\/\/\?\/UNC\/([^/]+)\/([^/]+)(?:\/(.*))?$/i.exec(normalized);
  if (longUnc) {
    return {
      rootPrefix: `//?/UNC/${longUnc[1]}/${longUnc[2]}`,
      segments: (longUnc[3] ?? "").split("/").filter(Boolean),
      caseInsensitive: true,
    };
  }
  // Long-path drive: //?/C:/...
  const longDrive = /^\/\/\?\/([a-z]:)(?:\/(.*))?$/i.exec(normalized);
  if (longDrive) {
    return {
      rootPrefix: `//?/${longDrive[1]}`,
      segments: (longDrive[2] ?? "").split("/").filter(Boolean),
      caseInsensitive: true,
    };
  }
  // Standard UNC: //server/share/...
  const unc = /^\/\/([^/]+)\/([^/]+)(?:\/(.*))?$/.exec(normalized);
  if (unc) {
    return {
      rootPrefix: `//${unc[1]}/${unc[2]}`,
      segments: (unc[3] ?? "").split("/").filter(Boolean),
      caseInsensitive: true,
    };
  }
  // Windows drive: C:/...
  const drive = /^([a-z]:)(?:\/(.*))?$/i.exec(normalized);
  if (drive) {
    return {
      rootPrefix: drive[1],
      segments: (drive[2] ?? "").split("/").filter(Boolean),
      caseInsensitive: true,
    };
  }
  // POSIX absolute: /...
  if (normalized.startsWith("/")) {
    return {
      rootPrefix: "/",
      segments: normalized.slice(1).split("/").filter(Boolean),
      caseInsensitive: false,
    };
  }
  // Relative path (e.g. root-relative workspace path)
  return {
    rootPrefix: "",
    segments: normalized.split("/").filter(Boolean),
    caseInsensitive: false,
  };
}

function formatPinnedRoot(rootPrefix: string, segments: string[]): string {
  if (!rootPrefix) return segments.join("/");
  if (rootPrefix === "/") return "/" + segments.join("/");
  return segments.length ? `${rootPrefix}/${segments.join("/")}` : rootPrefix;
}

export function markdownTarget(source: string, relative: string, boundaryRoot?: string) {
  if (!relative) return source;
  if (CONTROL_CHAR_RE.test(relative)) {
    throw new Error("Link contains invalid control characters");
  }
  const normalizedRel = relative.replace(/\\/g, "/");
  if (
    normalizedRel.startsWith("/")
    || WINDOWS_DRIVE_RE.test(normalizedRel)
    || SCHEME_RE.test(normalizedRel)
  ) {
    throw new Error("Link outside workspace");
  }

  const parsedSource = splitPinnedRoot(source);
  const segments = parsedSource.segments.slice(0, -1);

  for (const part of normalizedRel.split("/")) {
    if (part === "" || part === ".") continue;
    if (part.includes(":")) throw new Error("Link outside workspace");
    if (part === "..") {
      if (segments.length === 0) throw new Error("Link outside workspace");
      segments.pop();
    } else {
      segments.push(part);
    }
  }

  const resolved = formatPinnedRoot(parsedSource.rootPrefix, segments);
  if (boundaryRoot && !pathContainedInRoot(resolved, boundaryRoot)) {
    throw new Error("Link outside workspace");
  }
  return resolved;
}

function canonicalRootId(rootPrefix: string): string {
  if (!rootPrefix || rootPrefix === "/") return rootPrefix;
  return rootPrefix
    .replace(/^\/\/\?\/UNC\//i, "//")
    .replace(/^\/\/\?\//, "")
    .toLowerCase();
}

export function relativeMarkdownHref(from: string, to: string): string {
  const parsedFrom = splitPinnedRoot(from);
  const parsedTo = splitPinnedRoot(to);
  if (canonicalRootId(parsedFrom.rootPrefix) !== canonicalRootId(parsedTo.rootPrefix)) {
    throw new Error("Link outside workspace");
  }
  const dir = parsedFrom.segments.slice(0, -1);
  const target = parsedTo.segments.slice();
  const ci = parsedFrom.caseInsensitive || parsedTo.caseInsensitive;
  const sameSegment = (a: string, b: string) => (ci ? a.toLowerCase() === b.toLowerCase() : a === b);

  while (dir.length && target.length && sameSegment(dir[0], target[0])) {
    dir.shift();
    target.shift();
  }
  return "../".repeat(dir.length) + target.map(encodeURIComponent).join("/");
}

export function headingIndex(headings: string[], fragment: string) {
  const slug = (title: string) => title.normalize().trim().toLowerCase()
    .replace(/[^\p{Letter}\p{Number}\p{Mark}\s_-]/gu, "").replace(/\s+/g, "-");
  const seen = new Set<string>();
  const target = slug(fragment);
  return headings.findIndex((title) => {
    const base = slug(title);
    let id = base;
    for (let suffix = 1; seen.has(id); suffix++) id = base + "-" + suffix;
    seen.add(id);
    return !!target && id === target;
  });
}

interface Jump { key: string; fragment: string; line?: number }
export const useMarkdownJump = create<{ pending?: Jump }>(() => ({}));
let timeout: ReturnType<typeof setTimeout> | undefined;

export function requestMarkdownJump(key: string, fragment: string, line?: number) {
  clearTimeout(timeout);
  useMarkdownJump.setState({ pending: { key: documentPathKey(key), fragment, line } });
  timeout = setTimeout(() => useMarkdownJump.setState({ pending: undefined }), 15000);
}

export function consumeMarkdownJump(jump: Jump) {
  if (useMarkdownJump.getState().pending !== jump) return false;
  clearTimeout(timeout);
  useMarkdownJump.setState({ pending: undefined });
  return true;
}
