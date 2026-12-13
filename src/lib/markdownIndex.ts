import { Marked, type Tokens } from "marked";
import { markdownLink, markdownTarget } from "./markdownLinks";
import { documentPathKey } from "./openFile/pathIdentity";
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
    const file = !name || /\.(md|markdown|mdown)$/i.test(name) ? name : name + ".md";
    const href = file.split("/").map(encodeURIComponent).join("/") + (rest.length ? "#" + encodeURIComponent(rest.join("#")) : "");
    if (!markdownLink(href)) return;
    const text = (match[2] || match[1]).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
    return { type: "link", href, raw: match[0], text, tokens: [{ type: "text", raw: text, text }] };
  },
}] });

export interface Reference { path: string; lineNumber: number; lineText: string; target: string }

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
      } catch { /* Ignore malformed percent encoding in a single link. */ }
    });
    offset += block.raw.split("\n").length - 1;
  }
  return result;
}

interface CachedFile { stamp: string; refs: Reference[] }
export async function indexMarkdown(root: string, cache: Map<string, CachedFile>, signal: AbortSignal) {
  const dirs = [root];
  const next = new Map<string, CachedFile>();
  const paths = new Set<string>();
  let partial = false;
  const prefix = documentPathKey(root).replace(/\/$/, "") + "/";
  const contained = (path: string) => documentPathKey(path).startsWith(prefix);
  while (dirs.length) {
    signal.throwIfAborted();
    const listing = await sftpListLocalDetailed(dirs.pop()!);
    for (const file of listing.entries) {
      signal.throwIfAborted();
      const path = file.path.replace(/\\/g, "/");
      if (!contained(path)) continue;
      if (file.fileType === "dir" && file.name !== ".git") dirs.push(path);
      if (file.fileType !== "file" || !/\.(md|markdown|mdown)$/i.test(path)) continue;
      const key = documentPathKey(path);
      paths.add(key);
      const dirty = useDocumentStore.getState().documents[key];
      const stamp = file.mtime + ":" + file.size;
      const previous = cache.get(key);
      if (dirty?.dirty) next.set(key, { stamp: "", refs: references(path, dirty.content) });
      else if (previous?.stamp === stamp) next.set(key, previous);
      else {
        try {
          const data = await viewerReadText(path);
          if (data.truncated) partial = true;
          next.set(key, { stamp: data.truncated ? "" : stamp, refs: references(path, data.content) });
        } catch { partial = true; }
      }
    }
  }
  signal.throwIfAborted();
  cache.clear();
  const incoming = new Map<string, Reference[]>();
  const broken: Reference[] = [];
  for (const [key, item] of next) {
    cache.set(key, item);
    for (const ref of item.refs) {
      const target = documentPathKey(ref.target);
      if (contained(ref.target) && !paths.has(target)) broken.push(ref);
      if (!incoming.has(target)) incoming.set(target, []);
      incoming.get(target)!.push(ref);
    }
  }
  return { incoming, broken, partial };
}
