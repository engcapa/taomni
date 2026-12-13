import { useEffect, useState } from "react";
import { indexMarkdown, references, type Reference } from "../../../lib/markdownIndex";
import { Button } from "../../ui/Button";
import { useViewerLabels } from "../viewerLabels";
import { documentPathKey } from "../../../lib/openFile/pathIdentity";

export function referencesMarkdown(source: string, text: string, target: string) {
  return references(source, text).some((ref) => documentPathKey(ref.target) === documentPathKey(target));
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
  const [matches, setMatches] = useState<Reference[]>([]);
  const [broken, setBroken] = useState<Reference[]>([]);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [partial, setPartial] = useState(false);
  useEffect(() => {
    if (!open) return;
    const controller = new AbortController();
    const cache: Parameters<typeof indexMarkdown>[1] = new Map();
    let timer: ReturnType<typeof setTimeout>;
    setMatches([]);
    setBroken([]);
    const run = async () => {
      setBusy(true);
      try {
        const index = await indexMarkdown(root, cache, controller.signal);
        if (controller.signal.aborted) return;
        const key = documentPathKey(path);
        setMatches((index.incoming.get(key) ?? []).filter((item) => documentPathKey(item.path) !== key));
        setBroken(index.broken);
        setPartial(index.partial);
        setError("");
      } catch (reason) {
        if (!controller.signal.aborted) setError(String(reason));
      } finally {
        if (!controller.signal.aborted) {
          setBusy(false);
          timer = setTimeout(run, 5000);
        }
      }
    };
    void run();
    return () => { controller.abort(); clearTimeout(timer); };
  }, [open, revision, root, path]);

  return <div className="shrink-0 text-ui-small">
    <Button variant="ghost" data-testid="markdown-backlinks" aria-expanded={open} onClick={() => setOpen(!open)}>
      {label("反向链接", "Backlinks")}{open && (busy ? " …" : " (" + matches.length + ")")}
    </Button>
    {open && <div className="max-h-40 overflow-auto px-2" data-testid="markdown-backlinks-list">
      <Button variant="ghost" onClick={() => refresh(revision + 1)}>{label("刷新", "Refresh")}</Button>
      {error && <span role="alert" className="select-text">{error}</span>}
      {partial && <span role="status">{label("仅显示部分结果", "Partial results")}</span>}
      {broken.length > 0 && <div data-testid="markdown-broken-links">
        {label("失效链接", "Broken links")} ({broken.length})
        {broken.map((item, index) => <Button key={index} variant="ghost" title={item.target}
          onClick={() => navigate(relativeHref(path, item.path), item.lineNumber)}>
          {item.path} · {item.lineNumber} → {item.lineText}
        </Button>)}
      </div>}
      {matches.map((item, index) => <Button key={item.path + ":" + index} variant="ghost"
        className="w-full justify-start" title={item.lineText} onClick={() => navigate(relativeHref(path, item.path), item.lineNumber)}>
        <span className="truncate">{item.path} · {item.lineNumber} — {item.lineText}</span>
      </Button>)}
    </div>}
  </div>;
}
