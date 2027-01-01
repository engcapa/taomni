import { useEffect, useRef, type MouseEvent, type RefObject } from "react";
import { EditorView } from "@codemirror/view";
import {
  consumeMarkdownJump,
  headingIndex,
  markdownTarget,
  parseMarkdownHref,
  requestMarkdownJump,
  useMarkdownJump,
} from "../../../lib/markdownLinks";
import { isMailtoHref, openWebLink } from "../../../lib/webLinks/openWebLink";
import { openExternalUrl } from "../../../lib/sftp";
import { viewerStat, type ViewerDocument } from "../../../lib/viewer";
import type { MarkdownHeading } from "./markdownModel";

export function useMarkdownLinks(
  doc: ViewerDocument,
  active: boolean,
  headings: MarkdownHeading[],
  editor: RefObject<EditorView | null>,
  root: RefObject<HTMLDivElement | null>,
  report: (message: string) => void,
  label: (zh: string, en: string) => string,
  openOwned?: (file: string) => Promise<string>,
  local = true,
  workspaceId?: string,
  boundaryRoot?: string,
) {
  const pending = useMarkdownJump((state) => state.pending?.key === doc.key ? state.pending : undefined);
  const sequence = useRef(0);
  useEffect(() => () => { sequence.current++; }, [doc.key, active]);
  useEffect(() => {
    if (!active || !pending || doc.loading) return;
    const frame = requestAnimationFrame(() => {
      const view = editor.current;
      if (!view || !consumeMarkdownJump(pending)) return;
      const index = headingIndex(headings.map((item) => item.text), pending.fragment);
      const line = pending.line && Math.min(pending.line, view.state.doc.lines);
      const anchor = line ? view.state.doc.line(line).from : headings[index]?.from ?? 0;
      view.dispatch({ selection: { anchor }, effects: EditorView.scrollIntoView(anchor, { y: "start" }) });
      view.focus();
      const pane = root.current?.querySelector("[data-testid='markdown-preview']");
      if (pane) {
        pane.scrollTop = 0;
        pane.querySelectorAll("h1,h2,h3,h4,h5,h6")[index]?.scrollIntoView({ block: "start" });
      }
      if (pending.fragment && index < 0) report(label("未找到标题", "Heading not found") + " #" + pending.fragment);
    });
    return () => cancelAnimationFrame(frame);
  }, [active, doc.loading, editor, headings, label, pending, report, root]);

  async function navigate(href: string, line?: number) {
    const parsed = parseMarkdownHref(href);
    if (parsed.kind === "external") {
      if (isMailtoHref(parsed.href)) {
        // `mailto:` keeps the existing external/composer behaviour.
        await openExternalUrl(parsed.href);
        return;
      }
      const result = await openWebLink({ href: parsed.href, source: "markdown" });
      if (!result.ok) throw new Error(result.error);
      return;
    }
    if (parsed.kind === "invalid") {
      throw new Error(parsed.reason);
    }

    const token = ++sequence.current;
    const current = () => token === sequence.current;
    if (parsed.kind === "anchor") {
      requestMarkdownJump(doc.key, parsed.fragment, line);
      return;
    }

    try {
      if (openOwned) {
        if (!parsed.isMarkdown) {
          throw new Error(label("无法在当前笔记中打开该文件", "Cannot open non-Markdown link in this note"));
        }
        const key = await openOwned(parsed.file);
        if (!current()) return;
        requestMarkdownJump(key, parsed.fragment, line);
        return;
      }

      if (!local) throw new Error(label("仅支持本地文档", "Only local documents are supported"));
      const targetPath = markdownTarget(doc.path, parsed.file, boundaryRoot);
      const stat = await viewerStat(targetPath, boundaryRoot);
      if (!current()) return;
      if (!stat.isFile) throw new Error(label("无法打开文件", "Cannot open file") + " " + targetPath);
      const { openFile } = await import("../../../lib/openFile");
      if (!current()) return;
      const canonicalPath = stat.path || targetPath;
      await openFile(canonicalPath, {
        context: workspaceId ? "workspace-file" : "markdown-link",
        workspaceId,
        mode: "taomni",
        location: line ? { kind: "text", line, column: 1 }
          : parsed.isMarkdown ? { kind: "heading", fragment: parsed.fragment } : undefined,
        line: !parsed.isMarkdown ? line : undefined,
        stillCurrent: current,
      });
    } catch (error) {
      if (!current()) return;
      throw error;
    }
  }

  function capture(event: MouseEvent) {
    const href = event.target instanceof Element ? event.target.closest("a")?.getAttribute("href") : null;
    if (!href) return;
    const parsed = parseMarkdownHref(href);
    if (parsed.kind === "external") {
      event.preventDefault();
      event.stopPropagation();
      if (isMailtoHref(parsed.href)) {
        void openExternalUrl(parsed.href).catch((error) => report(String(error)));
        return;
      }
      void openWebLink({ href: parsed.href, source: "markdown" }).then((result) => {
        if (!result.ok) report(result.error);
      });
      return;
    }
    if (parsed.kind === "invalid") {
      event.preventDefault();
      event.stopPropagation();
      report(parsed.reason);
      return;
    }
    event.preventDefault();
    event.stopPropagation();
    void navigate(href).catch((error) => report(String(error)));
  }

  return { capture, navigate };
}
