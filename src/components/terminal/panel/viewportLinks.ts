import type { Terminal } from "@xterm/xterm";
import { parseFilePathLink } from "../../../lib/filePathLinks";

export interface ViewportLink {
  text: string;
  path: string;
  kind: "url" | "directory" | "file" | "path";
  line?: number;
}

export function terminalTarget(value: string, cwd: string | null, remote: boolean): ViewportLink | null {
  const text = value.trim().replace(/^(['"])(.*)\1$/, "$2");
  if (!text || /[\u0000-\u001f<>|\x60]/.test(text)) return null;
  if (/^https?:\/\//i.test(text)) {
    try {
      const url = new URL(text);
      if (url.username || url.password || /\s/.test(text)) return null;
      return { kind: "url", text, path: url.href };
    } catch { return null; }
  }
  if (remote && /^file:/i.test(text)) return null;
  const file = parseFilePathLink(value, remote ? null : cwd);
  if (file) return { kind: "file", text, ...file };
  if (/^[a-z][\w+.-]*:/i.test(text) && !/^[a-z]:[\\/]/i.test(text)) return null;
  if (/^[-$]|[=*?]/.test(text)) return null;
  const absolute = /^(?:\/|[a-z]:[\\/]|\\\\)/i.test(text);
  if (!absolute && !remote && (!cwd || text.startsWith("~"))) return null;
  if (!absolute && !/[\\/]/.test(text) && !/\.[a-z0-9_+-]+$/i.test(text) && !/^(README|LICENSE|Dockerfile|Makefile)$/i.test(text)) return null;
  const path = absolute || remote ? text : cwd!.replace(/[\\/]+$/, "") + "/" + text;
  return { text, path, kind: /[\\/]$/.test(text) ? "directory" : "path" };
}

/** Snapshot only visible buffer rows, joining soft wraps but never crossing a hard newline. */
export function viewportLinks(term: Terminal, cwd: string | null, remote: boolean): ViewportLink[] {
  const buffer = term.buffer.active;
  const lines: string[] = [];
  for (let y = buffer.viewportY; y < buffer.viewportY + term.rows; y++) {
    const row = buffer.getLine(y);
    if (!row) break;
    if (row.isWrapped && lines.length) lines[lines.length - 1] += row.translateToString(true);
    else lines.push(row.translateToString(true));
  }
  const found = new Map<string, ViewportLink>();
  for (const line of lines) {
    for (const token of line.matchAll(/"[^"]+"|'[^']+'|https?:\/\/[^\s<>"']+|[^\s<>"'()\[\]{},;]+/gi)) {
      const link = terminalTarget(token[0].replace(/[.,;，。)]+$/, ""), cwd, remote);
      if (link) found.set(JSON.stringify([link.path, link.line]), link);
    }
  }
  return [...found.values()];
}
