import { useEffect, useRef, useState } from "react";
import { Globe, ShieldAlert } from "lucide-react";
import { useT } from "../../lib/i18n";
import { browserSiteInfo, browserSiteRevoke, type SiteCapability,type SiteInfo } from "../../lib/ipc/browserSite";
import type { BrowserTab } from "../../lib/ipc/browser";
import { useBrowserStore } from "../../stores/browserStore";
import { Modal } from "../ui/Modal";
import { Button } from "../ui/Button";
export function BrowserSiteInfo({tab}:{tab:BrowserTab}) {
  const t=useT(); const lease=useBrowserStore(s=>s.leaseId);const epoch=useBrowserStore(s=>s.epoch);
  const stamp=JSON.stringify([lease,epoch,tab.id,tab.navId,tab.phase,tab.committedUrl,tab.pendingUrl,tab.error?.code]);
  // A live SiteInfo observation changes when loading settles, even for the
  // same already-committed document. Keep that disclosure open, but never
  // carry its data or a rule action across observations or owners.
  const sameCommittedPage = tab.kind === "web" && !!tab.committedUrl && !tab.error
    && (tab.phase === "loading" || tab.phase === "ready")
    && (!tab.pendingUrl || tab.pendingUrl === tab.committedUrl);
  const owner = sameCommittedPage
    ? JSON.stringify(["committed", lease, epoch, tab.id, tab.navId, tab.committedUrl])
    : JSON.stringify(["transition", tab.kind, stamp]);
  const btn=useRef<HTMLButtonElement>(null);const [shown,setShown]=useState<string|null>(null);
  const [record,setRecord]=useState<{stamp:string;data?:SiteInfo;failed?:boolean}|null>(null);const [retry,setRetry]=useState(0);
  const [changing,setChanging]=useState(false);const [mutationFailure,setMutationFailure]=useState<string|null>(null);
  const open=shown===owner;
  useEffect(()=>{ if(!open||!lease)return; let active=true;setRecord(null);
    void browserSiteInfo(lease,epoch,tab.id,tab.navId).then(data=>{
      if(active)setRecord(data.tabId === tab.id && data.navId === tab.navId ? {stamp,data} : {stamp,failed:true});
    }).catch(()=>{if(active)setRecord({stamp,failed:true});});
    return()=>{active=false;};
  },[open,lease,epoch,tab.id,tab.navId,stamp,retry]);
  useEffect(()=>{if(shown!==null&&shown!==owner)setShown(null);},[shown,owner]);
  const close=()=>{setShown(null);btn.current?.focus();};const entry=record?.stamp===stamp?record:null;const d=entry?.data;
  const states={local:t("browser.site.local"),pending:t("browser.site.pending"),https:t("browser.site.https"),http:t("browser.site.http"),"tls-rejected":t("browser.site.rejected"),unavailable:t("browser.site.unavailable")};
  const cert={verified:t("browser.site.verified"),mixed:t("browser.site.mixed"),rejected:t("browser.site.rejected"),"not-exposed":t("browser.site.notExposed"),"not-applicable":t("browser.site.notApplicable")};
  const routes={direct:t("browser.site.direct"),app:t("browser.site.app"),custom:t("browser.site.custom"),blocked:t("browser.site.blocked"),pending:t("browser.site.routePending"),unavailable:t("browser.site.unavailable"),applied:t("browser.site.unavailable")};
  const capName=(cap:SiteCapability)=>typeof cap==="object"?t("browser.site.external",{scheme:cap.external}):t(`browser.site.caps.${cap}`);
  const forget=async(cap:SiteCapability,revision:number)=>{if(!lease||changing)return;setChanging(true);setMutationFailure(null);try{await browserSiteRevoke(lease,epoch,tab.id,tab.navId,revision,cap);}catch{setMutationFailure(stamp);}finally{setChanging(false);setRetry(n=>n+1);}};
  return <><Button ref={btn} className="browser-site-button" data-testid="browser-site-info" aria-haspopup="dialog" aria-expanded={open} title={t("browser.site.title")} aria-label={t("browser.site.title")} onClick={()=>setShown(owner)}>{tab.error?.code==="TLS_FAILED"||tab.committedUrl?.startsWith("http:")?<ShieldAlert size={15} aria-hidden="true"/>:<Globe size={15} aria-hidden="true"/>}</Button>
    {open&&<Modal title={t("browser.site.title")} testId="browser-site-dialog" initialFocus='[data-testid="browser-site-close"]' onCancel={close} footer={<Button data-testid="browser-site-close" onClick={close}>{t("browser.site.close")}</Button>}>
      <div className="browser-dialog-form" aria-live="polite" aria-busy={!d&&!entry?.failed&&!!lease}>
        {d?<><dl className="browser-site-details"><dt>{t("browser.site.source")}</dt><dd data-testid="browser-site-origin" data-origin={d.origin??""} data-private-mode={typeof d.private === "boolean" ? String(d.private) : undefined}>{d.origin||states[d.state]}</dd><dt>{t("browser.site.connection")}</dt><dd data-testid="browser-site-connection">{states[d.state]}</dd><dt>{t("browser.site.certificate")}</dt><dd data-testid="browser-site-certificate">{cert[d.certificate.status]}</dd>{d.certificate.subject&&<><dt>{t("browser.site.subject")}</dt><dd>{d.certificate.subject}</dd></>}{d.certificate.issuer&&<><dt>{t("browser.site.issuer")}</dt><dd>{d.certificate.issuer}</dd></>}<dt>{t("browser.site.route")}</dt><dd data-testid="browser-site-route" data-route-state={d.routeState} data-egress={d.egress ?? ""}>{routes[d.egress??d.routeState]}</dd></dl>{d.origin&&<section aria-label={t("browser.site.rules")}><h3>{t("browser.site.rules")}</h3><div data-testid="browser-site-rules" data-rule-count={d.rules?.rows.length??-1}>{d.rules?d.rules.rows.length?d.rules.rows.map(row=><div key={JSON.stringify(row.capability)}><span>{capName(row.capability)} · {row.allow?t("browser.site.allow"):t("browser.site.deny")} · {row.duration==="session"?t("browser.site.session"):t("browser.site.persistent")}</span> <Button data-testid="browser-site-rule-revoke" disabled={changing} aria-label={t("browser.site.revokeNamed",{name:capName(row.capability)})} onClick={()=>void forget(row.capability,d.rules!.revision)}>{t("browser.site.revoke")}</Button></div>):<p>{t("browser.site.noRules")}</p>:<p>{t("browser.site.rulesUnavailable")}</p>}</div><details><summary data-testid="browser-site-policy">{t("browser.site.support")}</summary><p data-testid="browser-site-policy-detail">{t(`browser.site.engines.${d.permissionEngine}`)}</p><p>{t("browser.site.system")}</p></details>{mutationFailure===stamp&&<p role="alert">{t("browser.site.ruleChanged")}</p>}</section>}{d.private&&<p>{t("browser.privateLabel")}</p>}</>:entry?.failed||!lease?<><p role="alert">{t("browser.site.unavailable")}</p>{lease&&<Button data-testid="browser-site-retry" onClick={()=>setRetry(n=>n+1)}>{t("browser.site.retry")}</Button>}</>:<p>{t("browser.site.reading")}</p>}
      </div>
    </Modal>}
  </>;
}
