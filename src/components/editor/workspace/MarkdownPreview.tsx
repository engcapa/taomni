import { MarkdownBacklinks } from "../../viewer/markdown/MarkdownBacklinks";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  isWebLinkHref,
  isWebLinkMenuKeyEvent,
  useWebLinkMenu,
  webLinkAnchorFromSelection,
  webLinkAnchorFromTarget,
  webLinkMenuPointForAnchor,
} from "../../../lib/webLinks/openWebLink";
import { consumeMarkdownJump, headingIndex, useMarkdownJump } from "../../../lib/markdownLinks";
import { markdownDirectory } from "../../../lib/markdownAssets";
import { documentPathKey, joinRootPath } from "../../../lib/openFile/pathIdentity";
import { selectCodeWorkspaceUi, useCodeWorkspaceStore } from "../../../stores/codeWorkspaceStore";
import { useWorkspacePlatformStore } from "../../../stores/workspacePlatformStore";
import { useAppStore } from "../../../stores/appStore";
import DOMPurify from "dompurify";
import { renderFormatted } from "../../../lib/chat/renderFormatted";
import { useMarkdownPreviewSearch, type MarkdownPreviewSearchOwner } from "./useMarkdownPreviewSearch";
import {
  errorMessage,
  exportMermaidPng,
  exportMermaidSvg,
  hashString,
  type OpenFileState,
} from "./codeWorkspaceModel";
import { renderMermaid } from "./model/mermaid";
import { PreviewAppearanceControl, previewThemeStyle, usePreviewTheme, type PreviewAppearance } from "../../viewer/markdown/PreviewAppearance";
import "../../viewer/markdown/markdown.css";

type MermaidBlock = {
  source: string;
  index: number;
  wrapper: HTMLDivElement;
  diagram: HTMLDivElement;
  svgButton: HTMLButtonElement;
  pngButton: HTMLButtonElement;
};

export function MarkdownPreview({
  workspaceId, rootPath, onBacklink,
  file,
  onOpenHref,
  searchOwner,
}: {
  workspaceId?: string;
  rootPath?: string;
  onBacklink?: (href: string, line: number) => void;
  file: OpenFileState;
  onOpenHref: (href: string) => boolean;
  searchOwner?: MarkdownPreviewSearchOwner;
}) {
  const html = useMemo(() => renderFormatted(file.text, "md") ?? "", [file.text]);
  const rootRef = useRef<HTMLDivElement>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  const jump = useMarkdownJump((state) => state.pending?.key === workspaceId + ":" + file.key ? state.pending : undefined);
  useEffect(() => {
    if (!jump || file.loading) return;
    const frame = requestAnimationFrame(() => {
      const root = rootRef.current;
      if (!root || !consumeMarkdownJump(jump)) return;
      const headings = Array.from(contentRef.current?.querySelectorAll("h1,h2,h3,h4,h5,h6") ?? []);
      const index = headingIndex(headings.map((item) => item.textContent ?? ""), jump.fragment);
      root.scrollTop = 0;
      if (jump.line) {
        const count = file.text.split("\n").slice(0, jump.line).join("\n").match(/\]\(/g)?.length ?? 1;
        contentRef.current?.querySelectorAll("a")[count - 1]?.scrollIntoView({ block: "center" });
      } else if (index >= 0) headings[index].scrollIntoView({ block: "start" });
      else if (jump.fragment) useAppStore.getState().setStatusMessage("Heading not found #" + jump.fragment);
    });
    return () => cancelAnimationFrame(frame);
  }, [jump, file.loading, html]);
  const mermaidBlocks = useRef<MermaidBlock[]>([]);
  const search = useMarkdownPreviewSearch(rootRef, contentRef, html, searchOwner);
  const linkMenu = useWebLinkMenu();
  const [appearance, setAppearance] = useState<PreviewAppearance>("auto");
  const theme = usePreviewTheme(appearance);
  const workspaceRoots = useWorkspacePlatformStore((state) =>
    workspaceId ? state.workspaces.find((ws) => ws.id === workspaceId)?.rootFolders : undefined,
  );
  const workspaceOpenFiles = useCodeWorkspaceStore((state) =>
    workspaceId ? selectCodeWorkspaceUi(state, workspaceId).openFiles : undefined,
  );
  const backlinkTarget = useMemo(() => {
    const ref = file.ref;
    if (!ref) return null;
    if (ref.kind === "root" && rootPath) {
      return { root: rootPath, path: joinRootPath(rootPath, ref.path) };
    }
    if (ref.kind === "loose") {
      const dir = rootPath || markdownDirectory(ref.path);
      return dir ? { root: dir, path: ref.path.replace(/\\/g, "/") } : null;
    }
    return null;
  }, [file.ref, rootPath]);
  const workspaceDirtyMap = useMemo(() => {
    const map = new Map<string, string>();
    if (!workspaceOpenFiles) return map;
    for (const openFile of Object.values(workspaceOpenFiles)) {
      const openRef = openFile.ref;
      if (openFile.text === openFile.savedText || !openRef) continue;
      let absPath: string | null = null;
      if (openRef.kind === "loose") {
        absPath = openRef.path;
      } else if (openRef.kind === "root") {
        const ownerRoot = workspaceRoots?.find((item) => item.id === openRef.rootId)?.path
          ?? (file.ref?.kind === "root" && openRef.rootId === file.ref.rootId ? rootPath : undefined);
        if (ownerRoot) absPath = joinRootPath(ownerRoot, openRef.path);
      }
      if (absPath) map.set(documentPathKey(absPath), openFile.text);
    }
    return map;
  }, [workspaceOpenFiles, workspaceRoots, file.ref, rootPath]);
  const workspaceDirtyRevision = useMemo(() => {
    let sig = "";
    for (const [key, text] of workspaceDirtyMap) {
      sig += `${key}:${text.length}:${hashString(text)};`;
    }
    return sig;
  }, [workspaceDirtyMap]);
  const getUnsavedContent = useCallback(
    (pathKey: string) => workspaceDirtyMap.get(pathKey),
    [workspaceDirtyMap],
  );

  useEffect(() => {
    const root = contentRef.current;
    if (!root) return;
    const blocks = Array.from(root.querySelectorAll("pre > code.language-mermaid, pre > code.lang-mermaid"));
    let cancelled = false;

    const createBlock = (block: Element, index: number): MermaidBlock | null => {
      const source = block.textContent ?? "";
      const pre = block.parentElement;
      if (!pre) return null;
      const wrapper = document.createElement("div");
      wrapper.className = "my-3 border border-[var(--taomni-code-border)] bg-[var(--taomni-code-bg)]";
      wrapper.style.cssText = "background:var(--code-bg);color:var(--text);border-color:var(--divider)";
      const toolbar = document.createElement("div");
      toolbar.className = "h-8 flex items-center gap-1 border-b border-[var(--taomni-code-border)] px-2";
      const label = document.createElement("span");
      label.className = "min-w-0 flex-1 truncate text-ui-small font-semibold text-[var(--taomni-code-muted)]";
      label.textContent = `Mermaid ${index + 1}`;
      const svgButton = document.createElement("button");
      svgButton.type = "button";
      svgButton.className = "h-5 px-1.5 rounded text-ui-caption hover:bg-[var(--taomni-code-active-line-bg)]";
      svgButton.textContent = "SVG";
      const pngButton = document.createElement("button");
      pngButton.type = "button";
      pngButton.className = "h-5 px-1.5 rounded text-ui-caption hover:bg-[var(--taomni-code-active-line-bg)]";
      pngButton.textContent = "PNG";
      const diagram = document.createElement("div");
      diagram.className = "overflow-auto p-3";
      toolbar.append(label, svgButton, pngButton);
      wrapper.append(toolbar, diagram);
      pre.replaceWith(wrapper);
      return { source, index, wrapper, diagram, svgButton, pngButton };
    };
    // Theme changes replace only completed SVGs. Keep prose/search marks and
    // the old diagram's geometry while the asynchronous render is pending.
    mermaidBlocks.current = [
      ...mermaidBlocks.current.filter(({ wrapper }) => root.contains(wrapper)),
      ...blocks.map(createBlock).filter((block): block is MermaidBlock => block !== null),
    ];
    for (const { source, index, diagram, svgButton, pngButton } of mermaidBlocks.current) {
      void renderMermaid(`taomni-mermaid-${hashString(file.key)}-${hashString(source)}-${index}`, source, theme)
        .then((result) => {
          if (cancelled) return;
          diagram.innerHTML = DOMPurify.sanitize(result.svg, {
            USE_PROFILES: { svg: true, svgFilters: true },
          }) as unknown as string;
          const svg = diagram.querySelector("svg");
          if (!(svg instanceof SVGSVGElement)) return;
          svg.classList.add("max-w-full");
          svgButton.onclick = () => exportMermaidSvg(svg, `${file.title || "diagram"}-${index + 1}.svg`);
          pngButton.onclick = () => exportMermaidPng(svg, `${file.title || "diagram"}-${index + 1}.png`);
        })
        .catch((err) => {
          if (cancelled) return;
          diagram.className = "p-3 text-ui-body text-ui-danger";
          diagram.textContent = errorMessage(err);
        });
    }

    return () => {
      cancelled = true;
    };
  }, [file.key, file.title, html, theme]);

  return (
    <div
      ref={rootRef}
      onFocusCapture={search.onFocusCapture}
      onBlurCapture={search.onBlurCapture}
      tabIndex={-1}
      data-testid="code-workspace-markdown-preview"
      data-preview-theme={theme}
      style={{ ...previewThemeStyle(theme), background: "var(--bg)", color: "var(--text)" }}
      className="taomni-chat-md h-full min-h-0 overflow-auto bg-[var(--taomni-code-bg)] px-5 py-4 text-[length:var(--taomni-code-font-size)] leading-6 text-[var(--taomni-code-text)] focus-visible:keyboard-outline"
      onClick={(event) => {
        const target = event.target;
        if (!(target instanceof HTMLElement)) return;
        const anchor = target.closest("a");
        const href = anchor?.getAttribute("href");
        if (!href) return;
        if (onOpenHref(href)) {
          event.preventDefault();
        }
      }}
      onContextMenu={(event) => {
        const anchor = webLinkAnchorFromTarget(event.target);
        if (!anchor) return;
        const href = anchor.getAttribute("href") ?? "";
        if (!isWebLinkHref(href)) return;
        linkMenu.showWebLink({ event, href, source: "markdown", isValid: () => anchor.isConnected });
      }}
      onKeyDown={(event) => {
        if (event.defaultPrevented || !isWebLinkMenuKeyEvent(event)) return;
        const anchor = webLinkAnchorFromTarget(event.target) ?? webLinkAnchorFromSelection(document, contentRef.current);
        if (!anchor) return;
        const href = anchor.getAttribute("href") ?? "";
        if (!isWebLinkHref(href)) return;
        event.preventDefault();
        event.stopPropagation();
        const point = webLinkMenuPointForAnchor(anchor);
        linkMenu.showWebLinkAt(point.x, point.y, { href, source: "markdown", isValid: () => anchor.isConnected });
      }}
    >
      {linkMenu.render}
      {search.toolbar}
      {backlinkTarget && onBacklink && (
        <MarkdownBacklinks
          root={backlinkTarget.root}
          path={backlinkTarget.path}
          navigate={onBacklink}
          getUnsavedContent={getUnsavedContent}
          dirtyRevision={workspaceDirtyRevision}
        />
      )}
      <PreviewAppearanceControl value={appearance} onChange={setAppearance} />
      <div ref={contentRef} dangerouslySetInnerHTML={{ __html: html }} />
    </div>
  );
}
