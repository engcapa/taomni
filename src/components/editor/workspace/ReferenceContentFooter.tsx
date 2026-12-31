import { ExternalLink, FileCode2 } from "lucide-react";
import { useState, type KeyboardEvent, type MouseEvent } from "react";
import {
  isWebLinkMenuKeyEvent,
  useWebLinkMenu,
  webLinkAnchorFromSelection,
  webLinkAnchorFromTarget,
  webLinkMenuPointForAnchor,
} from "../../../lib/webLinks/openWebLink";
import {
  openExternalDocumentation,
  referenceHrefFromEventTarget,
  validateExternalDocUrl,
  type QuickDocContent,
} from "./referenceDocumentation";

interface ReferenceContentFooterProps {
  content: QuickDocContent;
  onOpenSource?: (content: QuickDocContent) => void;
}

export function ReferenceContentFooter({ content, onOpenSource }: ReferenceContentFooterProps) {
  const [openError, setOpenError] = useState<string | null>(null);
  const linkMenu = useWebLinkMenu({ report: (message) => setOpenError(message) });
  return (
    <div className="flex min-h-7 shrink-0 items-center gap-2 border-t border-[var(--taomni-code-border)] px-2 py-1 text-ui-caption text-[var(--taomni-code-muted)]">
      {linkMenu.render}
      <span className="min-w-0 flex-1 truncate" title={content.uri ?? content.source}>
        {content.source}
      </span>
      {openError && (
        <span role="status" className="truncate text-ui-danger" title={openError}>
          {openError}
        </span>
      )}
      {content.sourceLocation && onOpenSource && (
        <button
          type="button"
          className="inline-flex shrink-0 items-center gap-1 rounded px-1.5 py-0.5 hover:bg-[var(--taomni-code-active-line-bg)] hover:text-[var(--taomni-code-text)]"
          onClick={() => onOpenSource(content)}
        >
          <FileCode2 className="h-3 w-3" />
          Source
        </button>
      )}
      {content.links?.map((link) => {
        const decision = validateExternalDocUrl(link.url);
        return (
          <button
            key={`${link.label}:${link.url}`}
            type="button"
            aria-label={`Open external documentation: ${link.label}`}
            title={decision.kind === "allowed"
              ? `${link.label} (${new URL(decision.url).host})`
              : `External Documentation unavailable (${decision.reason})`}
            disabled={decision.kind !== "allowed"}
            className="inline-flex shrink-0 items-center gap-1 rounded px-1.5 py-0.5 hover:bg-[var(--taomni-code-active-line-bg)] hover:text-[var(--taomni-code-text)] disabled:opacity-40 disabled:hover:bg-transparent"
            onClick={() => {
              setOpenError(null);
              void openExternalDocumentation(link.url).then((result) => {
                if (result.kind === "unavailable") {
                  setOpenError(`External Documentation unavailable (${result.reason})`);
                }
              });
            }}
            onContextMenu={(event) => {
              if (decision.kind !== "allowed") return;
              event.preventDefault();
              event.stopPropagation();
              const anchor = event.currentTarget;
              linkMenu.showWebLink({ event, href: decision.url, source: "reference", isValid: () => anchor.isConnected });
            }}
            onKeyDown={(event) => {
              if (decision.kind !== "allowed" || !isWebLinkMenuKeyEvent(event)) return;
              event.preventDefault();
              event.stopPropagation();
              const anchor = event.currentTarget;
              const point = webLinkMenuPointForAnchor(anchor);
              linkMenu.showWebLinkAt(point.x, point.y, { href: decision.url, source: "reference", isValid: () => anchor.isConnected });
            }}
          >
            <ExternalLink className="h-3 w-3" />
            {link.label}
          </button>
        );
      })}
    </div>
  );
}

export function useReferenceBodyLinkHandler() {
  const [linkError, setLinkError] = useState<string | null>(null);
  const linkMenu = useWebLinkMenu({ report: (message) => setLinkError(message) });
  const onClick = (event: MouseEvent<HTMLElement>) => {
    const href = referenceHrefFromEventTarget(event.target);
    if (!href) return;
    event.preventDefault();
    event.stopPropagation();
    setLinkError(null);
    void openExternalDocumentation(href).then((result) => {
      if (result.kind === "unavailable") {
        setLinkError(`Link unavailable (${result.reason})`);
      }
    });
  };
  const onContextMenu = (event: MouseEvent<HTMLElement>) => {
    const anchor = webLinkAnchorFromTarget(event.target);
    const href = referenceHrefFromEventTarget(event.target);
    if (!href || validateExternalDocUrl(href).kind !== "allowed") return;
    event.preventDefault();
    event.stopPropagation();
    linkMenu.showWebLink({ event, href, source: "reference", isValid: () => !anchor || anchor.isConnected });
  };
  const onKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    if (event.defaultPrevented || !isWebLinkMenuKeyEvent(event)) return;
    const anchor = webLinkAnchorFromTarget(event.target) ?? webLinkAnchorFromSelection(document);
    const href = anchor?.getAttribute("href") ?? referenceHrefFromEventTarget(event.target) ?? "";
    if (!href || validateExternalDocUrl(href).kind !== "allowed") return;
    event.preventDefault();
    event.stopPropagation();
    const point = webLinkMenuPointForAnchor(anchor ?? event.currentTarget);
    linkMenu.showWebLinkAt(point.x, point.y, { href, source: "reference", isValid: () => !anchor || anchor.isConnected });
  };
  return { linkError, onClick, onContextMenu, onKeyDown, renderLinkMenu: linkMenu.render };
}
