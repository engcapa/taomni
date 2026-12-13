import { useEffect, useRef, type MouseEvent, type RefObject } from "react";
import { EditorView } from "@codemirror/view";
import { consumeMarkdownJump, headingIndex, markdownLink, markdownTarget, requestMarkdownJump, useMarkdownJump } from "../../../lib/markdownLinks";
import { viewerStat, type ViewerDocument } from "../../../lib/viewer";
import { documentPathKey } from "../../../lib/openFile/pathIdentity";
import type { MarkdownHeading } from "./markdownModel";

export function useMarkdownLinks(doc: ViewerDocument, active: boolean, headings: MarkdownHeading[],
  editor: RefObject<EditorView | null>, root: RefObject<HTMLDivElement | null>,
  report: (message: string) => void, label: (zh: string, en: string) => string,
  openOwned?: (file: string) => Promise<string>, local = true, workspaceId?: string) {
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
    const link = markdownLink(href);
    if (!link) return;
    const token = ++sequence.current;
    const current = () => token === sequence.current;
    let key = doc.key;
    if (link.file && openOwned) {
      key = await openOwned(link.file);
    } else if (link.file) {
      if (!local) throw new Error(label("仅支持本地文档", "Only local documents are supported"));
      const path = markdownTarget(doc.path, link.file);
      const stat = await viewerStat(path);
      if (!stat.isFile) throw new Error(label("无法打开文件", "Cannot open file") + " " + path);
      const { openFile } = await import("../../../lib/openFile");
      if (!current()) return;
      key = documentPathKey(stat.path || path);
      if (!await openFile(path, { context: workspaceId ? "workspace-file" : "markdown-link", workspaceId, mode: "taomni", stillCurrent: current })) return;
    }
    requestMarkdownJump(key, link.fragment, line);
  }

  function capture(event: MouseEvent) {
    const href = event.target instanceof Element ? event.target.closest("a")?.getAttribute("href") : null;
    if (!href || /^(?:[a-z][\w+.-]*:|[\\/])/i.test(href)) return;
    try {
      if (!markdownLink(href)) return;
      event.preventDefault();
      event.stopPropagation();
      void navigate(href).catch((error) => report(String(error)));
    } catch (error) {
      event.preventDefault();
      report(String(error));
    }
  }
  return { capture, navigate };
}
