import { invoke } from "@tauri-apps/api/core";
import { Marked, type Tokens } from "marked";
import { isMarkdownFilePath, markdownLink, markdownTarget } from "./markdownLinks";
import { documentPathKey, pathContainedInRoot } from "./openFile/pathIdentity";
import { sftpListLocalDetailed } from "./sftp";
import { viewerReadText } from "./viewer";
import { useDocumentStore } from "../stores/documentStore";

// A private extension keeps wiki syntax out of chat and leaves fenced and inline code alone.
export const noteParser = new Marked({ gfm: true, breaks: true, extensions: [{
  name: "wiki",
  level: "inline",
  start: (source) => source.indexOf("[["),
  tokenizer(source) {
    const match = /^\[\[([^\[\]|\n]+)(?:\|([^\]\n]+))?\]\]/.exec(source);
    if (!match) return;
    const [name, ...rest] = match[1].trim().split("#");
    const file = !name || isMarkdownFilePath(name) ? name : name + ".md";
    const href = file.split("/").map(encodeURIComponent).join("/") + (rest.length ? "#" + encodeURIComponent(rest.join("#")) : "");
    if (!markdownLink(href)) return;
    const text = (match[2] || match[1]).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
    return { type: "link", href, raw: match[0], text, tokens: [{ type: "text", raw: text, text }] };
  },
}] });

export interface Reference { path: string; lineNumber: number; lineText: string; target: string }

export interface CachedMarkdownFile {
  stamp: string;
  path: string;
  refs: Reference[];
}

export interface MarkdownIndexOptions {
  maxDepth?: number;
  maxFiles?: number;
  maxFileBytes?: number;
  maxTotalBytes?: number;
  getUnsavedContent?: (pathKey: string) => string | undefined;
}

export interface MarkdownIndexResult {
  incoming: Map<string, Reference[]>;
  broken: Reference[];
  unchecked: Reference[];
  unscannedDirs: string[];
  partial: boolean;
  truncated: boolean;
}

interface NativeMarkdownIndexFileEntry {
  path: string;
  stamp: string;
  size: number;
  content: string | null;
  truncated: boolean;
}

interface NativeMarkdownIndexScanResult {
  root: string;
  files: NativeMarkdownIndexFileEntry[];
  unscannedDirs: string[];
  partial: boolean;
  truncated: boolean;
  cancelled: boolean;
}

const DEFAULT_FALLBACK_SKIPPED_DIRS = new Set([
  ".git",
  "node_modules",
  "target",
  "dist",
  "build",
  ".next",
  ".nuxt",
  ".venv",
  "venv",
  "__pycache__",
  ".gradle",
  ".idea",
  ".cache",
  "vendor",
]);

let scanCounter = 0;

export function references(path: string, content: string) {
  const result: Reference[] = [];
  const tokens = noteParser.lexer(content);
  let offset = 0;
  for (const block of tokens) {
    let cursor = 0;
    noteParser.walkTokens([block], (token) => {
      if (token.type !== "link") return;
      try {
        const link = markdownLink((token as Tokens.Link).href);
        if (!link?.file) return;
        const start = Math.max(cursor, block.raw.indexOf(token.raw, cursor));
        cursor = start + token.raw.length;
        const lineNumber = offset + block.raw.slice(0, start).split("\n").length;
        result.push({ path, lineNumber, lineText: token.raw, target: markdownTarget(path, link.file) });
      } catch { /* Ignore malformed percent encoding or out-of-root links in a single item. */ }
    });
    offset += block.raw.split("\n").length - 1;
  }
  return result;
}

function getDirtyText(key: string, options?: MarkdownIndexOptions): string | undefined {
  const fromOverlay = options?.getUnsavedContent?.(key);
  if (fromOverlay !== undefined) return fromOverlay;
  const dirty = useDocumentStore.getState().documents[key];
  if (dirty?.dirty) return dirty.content;
  return undefined;
}

function isIpcUnavailable(error: unknown): boolean {
  const message = error instanceof Error ? error.message : String(error);
  return /__TAURI_INTERNALS__|Cannot read properties of undefined|not implemented|unknown command/i.test(message);
}

async function scanViaNativeCommand(
  root: string,
  cache: Map<string, CachedMarkdownFile>,
  signal: AbortSignal,
  options?: MarkdownIndexOptions,
): Promise<NativeMarkdownIndexScanResult | null> {
  const cachedStamps: Record<string, string> = {};
  for (const [key, item] of cache) {
    if (!item.stamp) continue;
    cachedStamps[key] = item.stamp;
    if (item.path && item.path !== key) cachedStamps[item.path] = item.stamp;
  }
  const scanId = `md-idx-${Date.now()}-${++scanCounter}`;
  const onAbort = () => {
    void invoke("workspace_search_cancel", { searchId: scanId }).catch(() => undefined);
  };
  signal.addEventListener("abort", onAbort, { once: true });
  try {
    const result = await invoke<NativeMarkdownIndexScanResult>("workspace_markdown_index_scan", {
      scanId,
      root,
      options: {
        maxDepth: options?.maxDepth,
        maxFiles: options?.maxFiles,
        maxFileBytes: options?.maxFileBytes,
        maxTotalBytes: options?.maxTotalBytes,
        cachedStamps,
      },
    });
    if (result && typeof result === "object" && Array.isArray(result.files)) {
      return result;
    }
    return null;
  } catch (error) {
    if (signal.aborted) throw error;
    if (isIpcUnavailable(error)) return null;
    throw error;
  } finally {
    signal.removeEventListener("abort", onAbort);
  }
}

async function scanViaFallbackWalker(
  root: string,
  cache: Map<string, CachedMarkdownFile>,
  signal: AbortSignal,
  options?: MarkdownIndexOptions,
): Promise<{
  next: Map<string, CachedMarkdownFile>;
  paths: Set<string>;
  unscannedDirs: string[];
  partial: boolean;
  truncated: boolean;
}> {
  const maxDepth = options?.maxDepth ?? 24;
  const maxFiles = options?.maxFiles ?? 2_000;
  const maxFileBytes = options?.maxFileBytes ?? 1024 * 1024;
  const maxTotalBytes = options?.maxTotalBytes ?? 32 * 1024 * 1024;

  const dirs: Array<{ path: string; depth: number }> = [{ path: root, depth: 0 }];
  const next = new Map<string, CachedMarkdownFile>();
  const paths = new Set<string>();
  const unscannedDirs: string[] = [];
  let partial = false;
  let truncated = false;
  let totalBytes = 0;

  while (dirs.length) {
    signal.throwIfAborted();
    const current = dirs.pop()!;
    let listing;
    try {
      listing = await sftpListLocalDetailed(current.path);
    } catch {
      partial = true;
      unscannedDirs.push(current.path.replace(/\\/g, "/"));
      continue;
    }
    for (const file of listing.entries) {
      signal.throwIfAborted();
      const path = file.path.replace(/\\/g, "/");
      if (!pathContainedInRoot(path, root)) continue;
      if (file.fileType === "dir") {
        if (DEFAULT_FALLBACK_SKIPPED_DIRS.has(file.name.toLowerCase())) {
          unscannedDirs.push(path);
          continue;
        }
        if (current.depth + 1 > maxDepth) {
          partial = true;
          truncated = true;
          unscannedDirs.push(path);
          continue;
        }
        dirs.push({ path, depth: current.depth + 1 });
        continue;
      }
      if (file.fileType !== "file" || !isMarkdownFilePath(path)) continue;
      if (paths.size >= maxFiles) {
        partial = true;
        truncated = true;
        break;
      }
      const key = documentPathKey(path);
      paths.add(key);
      const dirtyText = getDirtyText(key, options);
      const stamp = `${file.mtime}:${file.size}`;
      const previous = cache.get(key);
      if (dirtyText !== undefined) {
        next.set(key, { stamp: "", path, refs: references(path, dirtyText) });
      } else if (previous?.stamp === stamp) {
        next.set(key, { ...previous, path });
      } else if (file.size > maxFileBytes || totalBytes + file.size > maxTotalBytes) {
        partial = true;
        truncated = true;
        next.set(key, { stamp: "", path, refs: [] });
      } else {
        try {
          const data = await viewerReadText(path, maxFileBytes);
          totalBytes += data.content.length;
          if (data.truncated) {
            partial = true;
            truncated = true;
          }
          next.set(key, { stamp: data.truncated ? "" : stamp, path, refs: references(path, data.content) });
        } catch {
          partial = true;
          const parent = path.slice(0, Math.max(0, path.lastIndexOf("/")));
          if (parent) unscannedDirs.push(parent);
        }
      }
    }
    if (paths.size >= maxFiles) break;
  }

  return { next, paths, unscannedDirs, partial, truncated };
}

export async function indexMarkdown(
  root: string,
  cache: Map<string, CachedMarkdownFile>,
  signal: AbortSignal,
  options?: MarkdownIndexOptions,
): Promise<MarkdownIndexResult> {
  signal.throwIfAborted();
  let next = new Map<string, CachedMarkdownFile>();
  let paths = new Set<string>();
  let unscannedDirs: string[] = [];
  let partial = false;
  let truncated = false;
  let effectiveRoot = root;

  const nativeResult = await scanViaNativeCommand(root, cache, signal, options);
  signal.throwIfAborted();

  if (nativeResult) {
    if (nativeResult.cancelled) {
      throw new DOMException("Markdown index scan cancelled", "AbortError");
    }
    effectiveRoot = nativeResult.root || root;
    unscannedDirs = nativeResult.unscannedDirs ?? [];
    partial = nativeResult.partial;
    truncated = nativeResult.truncated;
    for (const file of nativeResult.files) {
      signal.throwIfAborted();
      const normalizedPath = file.path.replace(/\\/g, "/");
      const key = documentPathKey(normalizedPath);
      paths.add(key);
      const dirtyText = getDirtyText(key, options);
      const previous = cache.get(key);
      if (dirtyText !== undefined) {
        next.set(key, { stamp: "", path: normalizedPath, refs: references(normalizedPath, dirtyText) });
      } else if (file.content === null && !file.truncated && previous?.stamp === file.stamp) {
        next.set(key, { ...previous, path: normalizedPath });
      } else if (file.content !== null) {
        next.set(key, {
          stamp: file.truncated ? "" : file.stamp,
          path: normalizedPath,
          refs: references(normalizedPath, file.content),
        });
      } else {
        partial = true;
        next.set(key, { stamp: "", path: normalizedPath, refs: [] });
      }
    }
  } else {
    const fallback = await scanViaFallbackWalker(root, cache, signal, options);
    next = fallback.next;
    paths = fallback.paths;
    unscannedDirs = fallback.unscannedDirs;
    partial = fallback.partial;
    truncated = fallback.truncated;
  }

  signal.throwIfAborted();
  cache.clear();
  const incoming = new Map<string, Reference[]>();
  const broken: Reference[] = [];
  const unchecked: Reference[] = [];

  const isTargetUncovered = (targetPath: string): boolean => {
    if (truncated) return true;
    return unscannedDirs.some((dir) => pathContainedInRoot(targetPath, dir));
  };

  for (const [key, item] of next) {
    cache.set(key, item);
    for (const ref of item.refs) {
      const targetKey = documentPathKey(ref.target);
      if (pathContainedInRoot(ref.target, effectiveRoot) && !paths.has(targetKey)) {
        if (isTargetUncovered(ref.target)) {
          unchecked.push(ref);
          partial = true;
        } else {
          broken.push(ref);
        }
      }
      if (!incoming.has(targetKey)) incoming.set(targetKey, []);
      incoming.get(targetKey)!.push(ref);
    }
  }

  return { incoming, broken, unchecked, unscannedDirs, partial, truncated };
}
