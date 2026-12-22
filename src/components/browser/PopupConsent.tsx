import { useEffect, useState } from "react";
import { useT } from "../../lib/i18n";
import { runBrowserAction, useBrowserStore, type BrowserNoticeItem } from "../../stores/browserStore";
import { Button } from "../ui/Button";

type Decision = "once" | "session" | "always" | "deny" | "always-deny";

export function PopupConsent({ notice }: { notice: BrowserNoticeItem }) {
  const t = useT();
  const dismiss = useBrowserStore((s) => s.dismissNotice);
  const sourceExists = useBrowserStore((s) => s.snapshot?.group.tabs.some((tab) => tab.id === notice.tabId));
  const [busy, setBusy] = useState<Decision>();
  const [failed, setFailed] = useState(false);
  const protocol = notice.action?.startsWith("protocol:") ? notice.action.slice(9) : "";
  const origin = notice.origin ?? "";
  const kind=notice.action?.startsWith("site-permission:")?notice.action.slice("site-permission:".length):"";
  const current=useBrowserStore(s=>s.snapshot?.group.activeTabId===notice.tabId);
  const choices={once:"allow-once",session:"allow-session",always:"always-allow",deny:"deny","always-deny":"always-deny"} as const;

  useEffect(() => {
    if (!sourceExists || (kind && !current)) dismiss(notice.id);
    const timer = window.setTimeout(() => dismiss(notice.id), 60000);
    return () => window.clearTimeout(timer);
  }, [sourceExists,kind,current,dismiss,notice.id]);

  async function answer(decision: Decision) {
    if (busy || !notice.tabId || !notice.detailId) return;
    setBusy(decision);
    const result = await runBrowserAction(kind?{type:"permission.answer",tabId:notice.tabId,request:notice.detailId,choice:choices[decision]}:{
      type: "popup.answer", tabId: notice.tabId, request: notice.detailId, decision,
    });
    if (result?.accepted || decision === "deny") dismiss(notice.id);
    else {
      setBusy(undefined);
      setFailed(true);
    }
  }

  return (
    <div className="browser-notice flex-wrap" role="status" data-testid="browser-notice" data-notice-code={notice.code}>
      <span className="browser-notice-text basis-full">
        {failed ? t("browser.popupFailed") : kind ? t("browser.site.ask",{origin,capability:t(`browser.site.caps.${kind}`)}) : protocol
          ? t("browser.protocolAsk", { origin, scheme: protocol + ":" })
          : t("browser.popupAsk", { origin })}
      </span>
      <div className="flex flex-wrap items-center gap-1">
        <Button data-testid="browser-notice-dismiss" busy={busy === "deny"} disabled={!!busy}
          onClick={() => failed ? dismiss(notice.id) : void answer("deny")}>
          {failed ? t("browser.noticeDismiss") : t("browser.popupDeny")}
        </Button>
        {!failed && !protocol && (
          <><Button data-testid="browser-popup-deny-always" busy={busy==="always-deny"} disabled={!!busy} onClick={()=>void answer("always-deny")}>{t("browser.popupAlwaysDeny")}</Button>
          <Button data-testid="browser-popup-session" busy={busy==="session"} disabled={!!busy} onClick={()=>void answer("session")}>{t("browser.popupSession")}</Button>
          <Button data-testid="browser-popup-always" busy={busy === "always"} disabled={!!busy}
            onClick={() => void answer("always")}>{t("browser.popupAlways")}</Button></>
        )}
        {!failed && (
          <Button data-testid="browser-popup-once" busy={busy === "once"} disabled={!!busy}
            onClick={() => void answer("once")}>
            {protocol ? t("browser.protocolOpen") : t("browser.popupOnce")}
          </Button>
        )}
      </div>
    </div>
  );
}
