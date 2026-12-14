import { useEffect, useRef, useState } from "react";
import { indexMarkdown, references, type CachedMarkdownFile, type Reference } from "../../../lib/markdownIndex";
import { relativeMarkdownHref } from "../../../lib/markdownLinks";
import { documentPathKey } from "../../../lib/openFile/pathIdentity";
import { useDocumentStore } from "../../../stores/documentStore";
import { Button } from "../../ui/Button";
import { useViewerLabels } from "../viewerLabels";

export function referencesMarkdown(source: string, text: string, target: string) {
  return references(source, text).some((ref) => documentPathKey(ref.target) === documentPathKey(target));
}

function quickTextHash(text: string): number {
  let hash = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) {
    hash ^= text.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193);
  }
  return hash >>> 0;
}

export function MarkdownBacklinks({
  root,
  path,
  navigate,
  getUnsavedContent,
  dirtyRevision,
}: {
  root: string;
  path: string;
  navigate: (href: string, line: number) => void;
  getUnsavedContent?: (pathKey: string) => string | undefined;
  dirtyRevision?: string | number;
}) {
  const label = useViewerLabels();
  const [open, setOpen] = useState(false);
  const [revision, refresh] = useState(0);
  const [matches, setMatches] = useState<Reference[]>([]);
  const [broken, setBroken] = useState<Reference[]>([]);
  const [unchecked, setUnchecked] = useState<Reference[]>([]);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [partial, setPartial] = useState(false);
  const cacheRef = useRef<{ root: string; map: Map<string, CachedMarkdownFile> }>({
    root,
    map: new Map(),
  });
  const unsavedRef = useRef(getUnsavedContent);
  unsavedRef.current = getUnsavedContent;

  const storeDirtySignature = useDocumentStore((state) => {
    if (!open) return "";
    let sig = "";
    for (const [key, doc] of Object.entries(state.documents)) {
      if (doc.dirty) {
        sig += `${key}:${doc.content.length}:${quickTextHash(doc.content)};`;
      }
    }
    return sig;
  });

  useEffect(() => {
    if (!open) return;
    if (cacheRef.current.root !== root) {
      cacheRef.current = { root, map: new Map() };
    }
    const controller = new AbortController();
    const run = async () => {
      setBusy(true);
      try {
        const index = await indexMarkdown(root, cacheRef.current.map, controller.signal, {
          getUnsavedContent: unsavedRef.current,
        });
        if (controller.signal.aborted) return;
        const key = documentPathKey(path);
        setMatches((index.incoming.get(key) ?? []).filter((item) => documentPathKey(item.path) !== key));
        setBroken(index.broken);
        setUnchecked(index.unchecked);
        setPartial(index.partial);
        setError("");
      } catch (reason) {
        if (!controller.signal.aborted) setError(String(reason));
      } finally {
        if (!controller.signal.aborted) {
          setBusy(false);
        }
      }
    };
    void run();
    return () => {
      controller.abort();
    };
  }, [open, revision, root, path, storeDirtySignature, dirtyRevision]);

  const navigateSafe = (targetPath: string, lineNumber: number) => {
    try {
      navigate(relativeMarkdownHref(path, targetPath), lineNumber);
    } catch (err) {
      setError(String(err));
    }
  };

  return <div className="shrink-0 text-ui-small">
    <Button variant="ghost" data-testid="markdown-backlinks" aria-expanded={open} onClick={() => setOpen(!open)}>
      {label("反向链接", "Backlinks")}{open && (busy ? " …" : " (" + matches.length + ")")}
    </Button>
    {open && <div className="max-h-40 overflow-auto px-2" data-testid="markdown-backlinks-list">
      <Button variant="ghost" onClick={() => refresh((value) => value + 1)}>{label("刷新", "Refresh")}</Button>
      {error && <span role="alert" className="select-text">{error}</span>}
      {partial && <span role="status" data-testid="markdown-backlinks-partial">{label("部分目录未检查", "Some directories unchecked")}</span>}
      {broken.length > 0 && <div data-testid="markdown-broken-links">
        {label("失效链接", "Broken links")} ({broken.length})
        {broken.map((item, index) => <Button key={`${item.path}:${item.lineNumber}:${index}`} variant="ghost" title={item.target}
          onClick={() => navigateSafe(item.path, item.lineNumber)}>
          {item.path} · {item.lineNumber} → {item.lineText}
        </Button>)}
      </div>}
      {unchecked.length > 0 && <div data-testid="markdown-unchecked-links">
        {label("未检查链接", "Unchecked links")} ({unchecked.length})
        {unchecked.map((item, index) => <Button key={`${item.path}:${item.lineNumber}:${index}`} variant="ghost" title={item.target}
          onClick={() => navigateSafe(item.path, item.lineNumber)}>
          {item.path} · {item.lineNumber} → {item.lineText}
        </Button>)}
      </div>}
      {matches.map((item, index) => <Button key={item.path + ":" + index} variant="ghost"
        className="w-full justify-start" title={item.lineText} onClick={() => navigateSafe(item.path, item.lineNumber)}>
        <span className="truncate">{item.path} · {item.lineNumber} — {item.lineText}</span>
      </Button>)}
    </div>}
  </div>;
}
