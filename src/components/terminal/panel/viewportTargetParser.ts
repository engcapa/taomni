import { validateWebLinkHref } from "../../../lib/webLinks/openWebLink";
import { documentPathKey } from "../../../lib/openFile/pathIdentity";
import { normalizeLocalStartCwd } from "../../../lib/terminalCwd";
import type { AppPlatform } from "../../../lib/runtime";
import type { ViewportLink } from "./viewportLinks";

export interface TargetScope {
  cwd: string | null;
  remote: boolean;
  platform: AppPlatform;
  wsl?: boolean;
}

export interface ViewportTarget extends ViewportLink {
  id: string;
  column?: number;
  occurrences: number;
  blocked?: "unmapped" | "ambiguous";
}

const root = /^(?:[a-z]:[\\/]|\/|\\\\|~[\\/]|\.{1,2}[\\/])/i;
const knownName = /(?:^|[\\/])(?:Makefile|Dockerfile|README|LICENSE|CHANGELOG|Gemfile|Procfile|Jenkinsfile)$/i;
const extension = /\.[\p{L}\d_+-]{1,20}$/u;
const location = /(?::(\d+)(?::(\d+))?|\((\d+),(\d+)\)|#L(\d+)(?:C(\d+))?)$/i;

function trimWrapper(text: string): string {
  let result = text.replace(/^[([{（]+/, "").replace(/[，。；、,;.!！]+$/, "");
  for (const [left, right] of ["()", "[]", "{}", "（）"]) {
    let extra = result.split(right).length - result.split(left).length;
    while (extra-- > 0 && result.endsWith(right)) result = result.slice(0, -1);
  }
  return result;
}

// Consume whole tokens, including rejected schemes, so credentials or arguments
// cannot be rediscovered as a path inside an invalid URI.
function* candidates(line: string) {
  // A shell can redraw a quoted command across hard terminal rows. Consume
  // an unterminated quote up to the row boundary so a truncated extension
  // cannot be rediscovered as an independent filename.
  const tokens = /(?:"[^"]*(?:"|$)|'[^']*(?:'|$)|[^\s"'<>|])+/gu;
  for (const match of line.matchAll(/(?:^|\s)(?:PS )?[a-z]:[\\/][^>]*>/gi)) {
    line = line.slice(0, match.index) + " ".repeat(match[0].length) + line.slice(match.index + match[0].length);
  }
  let match;
  while ((match = tokens.exec(line))) {
    let value = trimWrapper(match[0]);
    const quoted = /^['"]/.test(value);
    if (quoted) {
      const end = value.indexOf(value[0], 1);
      const suffix = value.slice(end + 1);
      if (end < 1 || (suffix && location.exec(suffix)?.index !== 0)) continue;
      value = value.slice(1, end) + suffix;
    } else if (/["']/.test(value)) {
      // Embedded quoted strings belong to the surrounding command or URI.
      continue;
    }
    if (!value || /^[-$]/.test(value) || /^[\w-]+=/.test(value)) continue;
    let ambiguous = false;
    if (!quoted && root.test(value) && !extension.test(value) && !location.test(value)
      && !knownName.test(value) && !/[\\/]$/.test(value)) {
      // A rooted path may contain real spaces. Stop at another root, log
      // delimiter, quoted field, or the first complete file name.
      const rest = line.slice(tokens.lastIndex).split(/\s+(?=(?:[a-z]:[\\/]|\.{1,2}[\\/]|[~/\\]|-|[a-z][\w+.-]*:|[|"'<>]))|[\t|<>]/i, 1)[0];
      const suffix = /^ +[^"'\r\n]*?\.[\p{L}\d_+-]{1,20}(?::\d+(?::\d+)?|\(\d+,\d+\)|#L\d+(?:C\d+)?)?(?=$|[\s，。,;])/iu.exec(rest);
      if (suffix) {
        value += suffix[0];
        tokens.lastIndex += suffix[0].length;
      } else if (/^ +\S/.test(rest) && !/[,;:]$/.test(match[0])) {
        value += rest.trimEnd();
        tokens.lastIndex += rest.length;
        ambiguous = true;
      }
    }
    yield { value, ambiguous };
  }
}

function decodedLocalUri(raw: string): string | null {
  try {
    const url = new URL(raw);
    if (url.username || url.password || url.search || (url.hostname && url.hostname !== "localhost")) return null;
    // URL normalisation would otherwise silently discard attempts to cross a drive root.
    const path = raw.replace(/^file:\/\/(?:localhost)?/i, "").split("#", 1)[0];
    if (!/^\/[^/\\]/.test(path) || /%2f|%5c/i.test(path)) return null;
    return decodeURIComponent(path) + url.hash;
  } catch {
    return null;
  }
}

function windowsPath(value: string, wsl?: boolean) {
  if (value.startsWith("//")) return value.replace(/\//g, "\\");
  if (wsl && /^\/mnt\/[a-z](?:\/|$)/i.test(value)) value = value.slice(4);
  return normalizeLocalStartCwd(value, "windows");
}

function resolvePath(text: string, scope: TargetScope): { path: string; blocked?: ViewportTarget["blocked"] } | null {
  const windows = !scope.remote && scope.platform === "windows";
  if (/^(?:[\\/]{2}[?.][\\/]|[\\/]\?\?\\)/.test(text)) return null;
  if (!windows && (/^[a-z]:[\\/]/i.test(text) || text.startsWith("\\\\"))) return null;
  if (text.startsWith("~") && (!scope.remote || !text.startsWith("~/"))) return null;
  let path = text;
  if (!root.test(text) || /^\.\.?[\\/]/.test(text)) {
    if (!scope.cwd || !/^(?:\/|[a-z]:[\\/]|\\\\|~\/)/i.test(scope.cwd)) return null;
    path = scope.cwd.replace(/[\\/]+$/, "") + "/" + text.replace(/^\.\//, "");
  }
  if (windows) {
    const native = windowsPath(path, scope.wsl);
    if (!native) return { path, blocked: "unmapped" };
    path = native.replace(/\\/g, "/");
    if (/^\/\/[?.]\//.test(path) || /[:*?]/.test(path.replace(/^[a-z]:/i, ""))) return null;
  }
  const unc = windows && path.startsWith("//");
  const prefix = unc ? /^\/\/[^/]+\/[^/]+(?=\/|$)/.exec(path)?.[0]
    : windows ? /^[a-z]:\//i.exec(path)?.[0] : path.startsWith("~/") ? "~/" : "/";
  if (!prefix || (unc && prefix.slice(2).split("/").some((part) => part === "." || part === ".."))) return null;
  const parts: string[] = [];
  for (const part of path.slice(prefix.length).split("/")) {
    if (!part || part === ".") continue;
    if (part === "..") {
      if (!parts.length) return null;
      parts.pop();
    } else parts.push(part);
  }
  const normalized = prefix + (unc ? "/" : "") + parts.join("/") + (parts.length && path.endsWith("/") ? "/" : "");
  return { path: windows ? normalized.replace(/\//g, "\\") : normalized };
}

function pathKey(path: string, scope: TargetScope) {
  return scope.remote ? path.replace(/\/+$/, "") : documentPathKey(path);
}

function parse(text: string, scope: TargetScope, ambiguous: boolean): ViewportTarget | null {
  if (/^https?:\/\//i.test(text)) {
    const url = validateWebLinkHref(text);
    if (!url.ok) return null;
    return { id: url.href, text, path: url.href, kind: "url", occurrences: 1 };
  }
  let raw = text;
  if (/^file:\/\//i.test(text)) {
    if (scope.remote) return null;
    raw = decodedLocalUri(text) ?? "";
  }
  if (!raw || /[\u0000-\u001f<>|\x60=*?]/.test(raw) || /^(?:javascript|data|mailto|ssh|ftp):/i.test(raw)) return null;
  const pos = location.exec(raw);
  const line = pos ? Number(pos[1] ?? pos[3] ?? pos[5]) : undefined;
  const col = pos?.[2] ?? pos?.[4] ?? pos?.[6];
  const column = col ? Number(col) : undefined;
  if ([line, column].some((n) => n !== undefined && (!Number.isSafeInteger(n) || n <= 0))) return null;
  if (pos) raw = raw.slice(0, pos.index);
  if (/^[a-z][\w+.-]*:/i.test(raw) && !/^[a-z]:[\\/]/i.test(raw)) return null;
  const fileHint = extension.test(raw) || knownName.test(raw);
  if (!fileHint && !/[\\/]/.test(raw)) return null;
  const resolved = resolvePath(raw, scope);
  if (!resolved) return null;
  const blocked = resolved.blocked ?? (ambiguous ? "ambiguous" : undefined);
  const key = pathKey(resolved.path, scope);
  const id = JSON.stringify([key, line, column]);
  // A dot or a familiar basename is useful for tokenization, not proof of type.
  const kind = blocked ? "path" : /[\\/]$/.test(raw) ? "directory" : "path";
  return { id, text, path: resolved.path, line, column, kind, blocked, occurrences: 1 };
}

export function parseViewportTargets(lines: string[], scope: TargetScope): ViewportTarget[] {
  const targets = new Map<string, ViewportTarget>();
  for (const line of lines) {
    for (const { value, ambiguous } of candidates(line)) {
      const item = parse(value, scope, ambiguous);
      if (!item) continue;
      const prior = targets.get(item.id);
      if (!prior) targets.set(item.id, item);
      else {
        prior.occurrences++;
        if (item.kind === "directory") prior.kind = "directory";
        if (!item.blocked) prior.blocked = undefined;
      }
    }
  }
  // An ancestor of another visible path is a directory even without a
  // trailing separator. Keep remote paths case sensitive on Windows hosts.
  const keyOf = (path: string) => pathKey(path, scope);
  const directories = new Set<string>();
  if (scope.cwd && root.test(scope.cwd)) {
    const cwd = resolvePath(scope.cwd, scope);
    if (cwd && !cwd.blocked) directories.add(keyOf(cwd.path));
  }
  for (const item of targets.values()) {
    if (item.kind === "url" || item.blocked) continue;
    const key = keyOf(item.path);
    if (item.kind === "directory") directories.add(key);
    for (let i = key.lastIndexOf("/"); i > 0; i = key.lastIndexOf("/", i - 1)) {
      directories.add(key.slice(0, i));
    }
  }
  for (const item of targets.values()) {
    if (!item.blocked && item.kind === "path" && directories.has(keyOf(item.path))) item.kind = "directory";
  }
  return [...targets.values()];
}
