import { parseViewportTargets, type ViewportTarget } from "./viewportTargetParser";
import { getAppPlatform } from "../../../lib/runtime";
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

/** Only the wrap flag of the first row below the viewport is inspected. */
export function viewportLinks(term: Terminal, cwd: string | null, remote: boolean, wsl = false): ViewportTarget[] {
  const buffer = term.buffer.active;
  const start = buffer.viewportY;
  const lines: string[] = [];
  let current = "";
  let truncated = false;
  let row = buffer.getLine(start);
  for (let y = start; row && y < start + term.rows; y++) {
    if (y === start && row.isWrapped) truncated = true;
    const next = buffer.getLine(y + 1);
    if (!truncated) current += row.translateToString(!next?.isWrapped);
    if (!next?.isWrapped) {
      if (current) lines.push(current);
      current = "";
      truncated = false;
    }
    row = next;
  }
  return parseViewportTargets(lines, { cwd, remote, platform: getAppPlatform(), wsl });
}
