import { useEffect, useRef, useState } from "react";
import { CircleAlert, X } from "lucide-react";
import { onAgentBrowserUnavailable } from "../../lib/agentBrowserGuard";
import { useT } from "../../lib/i18n";
import { IconButton } from "../ui/IconButton";
import { CopyErrorDetails } from "../ui/Toast";

/** Stale requests in conversation history are informational. Never offer a
 * decision or display a tool-supplied title, arguments or preview here. */
export function AgentBrowserUnavailable({ onClose, count = 1 }: { onClose?: () => void; count?: number }) {
  const t = useT();
  const message = t("agentBrowser.unavailable");
  return <div role="alert" data-testid="agent-browser-unavailable"
    className="flex max-w-md items-start gap-2 rounded border border-ui-danger-border bg-[var(--taomni-panel-bg)] p-3 text-ui-body text-ui-danger"
    onKeyDown={event => {
      if (onClose && event.key === "Escape" && !event.nativeEvent.isComposing) {
        event.preventDefault();
        event.stopPropagation();
        onClose();
      }
    }}>
    <CircleAlert aria-hidden="true" size={16} className="mt-0.5 shrink-0" />
    <p className="min-w-0 flex-1 break-words">{message}{count > 1 && <span> ×{count}</span>}</p>
    <CopyErrorDetails message={message} />
    {onClose && <IconButton data-testid="agent-browser-unavailable-close" label={t("common.close")} onClick={onClose}>
      <X aria-hidden="true" size={15} />
    </IconButton>}
  </div>;
}

/** Live failures never enter the permission queue or displace a pending card. */
export function AgentBrowserNotice() {
  const [count, setCount] = useState(0);
  const root = useRef<HTMLDivElement>(null);
  const origin = useRef<HTMLElement | null>(null);
  useEffect(() => onAgentBrowserUnavailable(() => {
    const focused = document.activeElement;
    if (focused instanceof HTMLElement && !root.current?.contains(focused)) origin.current = focused;
    setCount(value => value + 1);
  }), []);

  if (!count) return null;
  return <div ref={root} data-tao-floating-portal="" className="fixed bottom-4 right-4 z-[var(--taomni-z-toast)] max-w-[calc(100vw-2rem)] shadow-[var(--taomni-shadow-md)]">
    <AgentBrowserUnavailable count={count} onClose={() => {
      const returnFocus = root.current?.contains(document.activeElement);
      setCount(0);
      if (returnFocus && origin.current?.isConnected) origin.current.focus({ preventScroll: true });
      origin.current = null;
    }} />
  </div>;
}
