import { create } from "zustand";
import { documentPathKey } from "./openFile/pathIdentity";

export function markdownLink(href: string) {
  const raw = href.trim();
  if (!raw || /^(?:[a-z][\w+.-]*:|[\\/])/i.test(raw)) return null;
  const hash = raw.indexOf("#");
  const file = decodeURIComponent((hash < 0 ? raw : raw.slice(0, hash)).split("?")[0]).replace(/\\/g, "/");
  if ((!file && hash < 0) || (file && !/\.(md|markdown|mdown)$/i.test(file)) || /^(?:\/|[a-z]:)|[\0\r\n]/i.test(file)) return null;
  return { file, fragment: hash < 0 ? "" : decodeURIComponent(raw.slice(hash + 1)) };
}

export function markdownTarget(source: string, relative: string) {
  if (!relative) return source;
  const parts = source.replace(/\\/g, "/").split("/");
  parts.pop();
  const limit = parts[0] === "" || /^[a-z]:$/i.test(parts[0]) ? 1 : 0;
  for (const part of relative.split("/")) {
    if (part === "" || part === ".") continue;
    if (part === "..") {
      if (parts.length <= limit) throw new Error("Link outside workspace");
      parts.pop();
    } else parts.push(part);
  }
  return parts.join("/");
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
