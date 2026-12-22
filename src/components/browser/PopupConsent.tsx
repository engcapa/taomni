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
  const reviewed=notice.action?.startsWith("protocol:review:")??false;
  const protocol = reviewed?notice.action!.slice("protocol:review:".length):notice.action?.startsWith("protocol:") ? notice.action.slice(9) : "";
  const [detail,setDetail]=useState<{application?:string;target?:string;canRemember?:boolean}>();
  const [reading,setReading]=useState(false);
  const [expanded,setExpanded]=useState(false);
  const origin = notice.origin ?? "";
  const kind=notice.action?.startsWith("site-permission:")?notice.action.slice("site-permission:".length):"";
  const current=useBrowserStore(s=>s.snapshot?.group.activeTabId===notice.tabId);
  const choices={once:"allow-once",session:"allow-session",always:"always-allow",deny:"deny","always-deny":"always-deny"} as const;

  useEffect(()=>{
    let live=true;
    if(!reviewed||!current||!notice.tabId||!notice.detailId)return;
    setReading(true);
    void runBrowserAction({type:"protocol.details",tabId:notice.tabId,request:notice.detailId,reveal:expanded}).then(r=>{
      if(!live)return;
      if(r?.accepted&&r.result&&typeof r.result==="object")setDetail(r.result as typeof detail);else setFailed(true);
    }).finally(()=>{if(live)setReading(false)});
    return ()=>{live=false};
  },[reviewed,current,expanded,notice.id,notice.tabId,notice.detailId]);
  useEffect(() => {
    if (!sourceExists || ((kind||reviewed) && !current)) dismiss(notice.id);
    const timer = window.setTimeout(() => dismiss(notice.id), 60000);
    return () => window.clearTimeout(timer);
  }, [sourceExists,kind,reviewed,current,dismiss,notice.id]);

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
      {reviewed&&!failed&&<div className="basis-full space-y-1">
        <p data-testid="browser-protocol-application">{t("browser.protocolApplication",{app:detail?.application??t("browser.protocolHandlerUnknown")})}</p>
        <Button data-testid="browser-protocol-details" aria-expanded={expanded} disabled={reading||!!busy} onClick={()=>setExpanded(v=>!v)}>{t(expanded?"browser.protocolHide":"browser.protocolShow")}</Button>
        {expanded&&detail?.target&&<p data-testid="browser-protocol-target" className="break-all">{detail.target}</p>}
      </div>}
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
        {reviewed&&!failed&&<><Button data-testid="browser-protocol-deny-always" disabled={!!busy||reading} onClick={()=>void answer("always-deny")}>{t("browser.popupAlwaysDeny")}</Button>
        {detail?.canRemember&&<Button data-testid="browser-protocol-remember" disabled={!!busy||reading} onClick={()=>void answer("always")}>{t("browser.protocolRemember")}</Button>}</>}
        {!failed && (
          <Button data-testid="browser-popup-once" busy={busy === "once"} disabled={!!busy||(reviewed&&reading)}
            onClick={() => void answer("once")}>
            {protocol ? t("browser.protocolOpen") : t("browser.popupOnce")}
          </Button>
        )}
      </div>
    </div>
  );
}
