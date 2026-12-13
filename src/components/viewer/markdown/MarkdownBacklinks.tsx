import { useEffect, useState } from "react";
import { marked } from "marked";
import { Button } from "../../ui/Button";
import { useViewerLabels } from "../viewerLabels";
import { newWorkspaceSearchId, subscribeWorkspaceSearch, workspaceSearchCancel, workspaceSearchStart,
  type WorkspaceSearchMatch } from "../../../lib/editor/workspaceSearch";
import { markdownLink, markdownTarget } from "../../../lib/markdownLinks";
import { documentPathKey } from "../../../lib/openFile/pathIdentity";

export function referencesMarkdown(source: string, text: string, target: string) {
  let found = false;
  marked.walkTokens(marked.lexer(text), (token) => {
    if (token.type !== "link") return;
    try {
      const link = markdownLink(token.href);
      if (link?.file && documentPathKey(markdownTarget(source, link.file)) === documentPathKey(target)) found = true;
    } catch { /* Ignore an invalid link without losing the remaining matches. */ }
  });
  return found;
}

function relativeHref(from: string, to: string) {
  const dir = from.split("/").slice(0, -1);
  const path = to.split("/");
  while (dir.length && dir[0] === path[0]) { dir.shift(); path.shift(); }
  return "../".repeat(dir.length) + path.map(encodeURIComponent).join("/");
}

export function MarkdownBacklinks({ root, path, navigate }: {
  root: string; path: string; navigate: (href: string, line: number) => void;
}) {
  const label = useViewerLabels();
  const [open, setOpen] = useState(false);
  const [revision, refresh] = useState(0);
  const [matches, setMatches] = useState<WorkspaceSearchMatch[]>([]);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [partial, setPartial] = useState(false);
  useEffect(() => {
    if (!open) return;
    let disposed = false;
    let searchId = "";
    let unsubscribe: (() => void) | undefined;
    let timer: ReturnType<typeof setTimeout> | undefined;
    setMatches([]);
    setError("");
    const run = async () => {
      const id = newWorkspaceSearchId();
      searchId = id;
      const results: WorkspaceSearchMatch[] = [];
      setBusy(true);
      try {
        const stop = await subscribeWorkspaceSearch(id, (event) => {
          if (disposed || event.searchId !== searchId) return;
          if (event.kind === "batch") {
            for (const item of event.matches) {
              if (item.path !== path && referencesMarkdown(item.path, item.lineText, path)) results.push(item);
            }
            return;
          }
          unsubscribe?.();
          unsubscribe = undefined;
          searchId = "";
          setBusy(false);
          setError(event.error ?? "");
          setPartial(event.truncated);
          setMatches(results);
          if (!event.error) timer = setTimeout(() => void run(), 10000);
        });
        if (disposed) { stop(); return; }
        unsubscribe = stop;
        await workspaceSearchStart(id, [{ id: "markdown", path: root, name: root }], "](", { markdownOnly: true });
        if (disposed) void workspaceSearchCancel(id).catch(() => {});
      } catch (reason) {
        unsubscribe?.();
        if (!disposed) { setError(String(reason)); setBusy(false); }
      }
    };
    void run();
    return () => {
      disposed = true;
      clearTimeout(timer);
      unsubscribe?.();
      if (searchId) void workspaceSearchCancel(searchId).catch(() => {});
    };
  }, [open, revision, root, path]);

  return <div className="shrink-0 text-ui-small">
    <Button variant="ghost" data-testid="markdown-backlinks" aria-expanded={open} onClick={() => setOpen(!open)}>
      {label("反向链接", "Backlinks")}{open && (busy ? " …" : " (" + matches.length + ")")}
    </Button>
    {open && <div className="max-h-40 overflow-auto px-2" data-testid="markdown-backlinks-list">
      <Button variant="ghost" onClick={() => refresh(revision + 1)}>{label("刷新", "Refresh")}</Button>
      {error && <span role="alert" className="select-text">{error}</span>}
      {partial && <span role="status">{label("仅显示部分结果", "Partial results")}</span>}
      {matches.map((item) => <Button key={item.path + ":" + item.lineNumber} variant="ghost"
        className="w-full justify-start" title={item.lineText} onClick={() => navigate(relativeHref(path, item.path), item.lineNumber)}>
        <span className="truncate">{item.path} · {item.lineNumber} — {item.lineText}</span>
      </Button>)}
    </div>}
  </div>;
}
