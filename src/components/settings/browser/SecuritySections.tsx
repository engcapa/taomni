import {useCallback,useEffect,useRef,useState,type ReactNode} from "react";
import {useT} from "../../../lib/i18n";
import {browserSettingsScope,type BrowserSettingsScope} from "../../../lib/ipc/browserSecurity";
import {useBrowserStore} from "../../../stores/browserStore";
import {IdentityManagement} from "../../browser/BrowserIdentityManagement";
import {IdentityRules} from "../../browser/BrowserIdentityRouting";
import {StartupPreference} from "../../browser/BrowserStartup";
import {IdentityCopyOptions,noCopy} from "../../browser/BrowserIdentityCopyOptions";
import {NativeNetworkBoundaries} from "./NativeNetworkBoundaries";
import {NativeInteractions} from "./NativeInteractions";
import {Button} from "../../ui/Button";

export function SecurityGroup({id,children}:{id:string;children:ReactNode}){
 const t=useT();return <section data-testid="browser-settings-category" data-category={id} aria-label={t(`browserSettings.security.${id}`)} className="mt-4 min-w-0"><h3 className="text-ui-title font-semibold">{t(`browserSettings.security.${id}`)}</h3>{children}</section>;
}
export function BrowserIdentitySettings(){
 const t=useT(),directory=useBrowserStore(s=>s.identityDirectory);
 const [busy,setBusy]=useState(false),[failed,setFailed]=useState(false),[name,setName]=useState(""),[copy,setCopy]=useState(noCopy);
 const read=useCallback(async()=>{setFailed(false);try{await useBrowserStore.getState().refreshIdentityList()}catch{setFailed(true)}},[]);
 useEffect(()=>{void read()},[read]);
 const create=async()=>{if(busy||!directory||!name.trim())return;setBusy(true);setFailed(false);
 try{const res=await useBrowserStore.getState().applyIdentityAction(Object.values(copy).some(Boolean)?{type:"createFromCurrent",name:name.trim(),copy}:{type:"create",name:name.trim()},{expectedRevision:directory.revision});if(!res.accepted)throw Error();setName("");setCopy(noCopy)}catch{setFailed(true)}finally{setBusy(false)}};
 return <div className="space-y-2" data-testid="browser-settings-identities">
 {directory&&<><StartupPreference directory={directory}/><IdentityManagement directory={directory}/><IdentityRules/>
 <label className="browser-dialog-field"><span>{t("browser.identityName")}</span><input className="taomni-input" data-testid="browser-settings-identity-name" value={name} onChange={e=>setName(e.target.value)} disabled={busy}/></label>
 <IdentityCopyOptions value={copy} onChange={setCopy} disabled={busy}/>
 <Button data-testid="browser-settings-identity-create" disabled={busy||!name.trim()} onClick={()=>void create()}>{t("browser.identityCreate")}</Button></>}
 {failed&&<p role="alert">{t("browser.identityFailed")} <Button onClick={()=>void read()}>{t("browserSettings.security.refreshDirectory")}</Button></p>}</div>;
}
export function useSecurityScope(){
 const [scope,setScope]=useState<BrowserSettingsScope|null>(null),[error,setError]=useState(false),[working,setWorking]=useState(false);
 const active=useBrowserStore(s=>s.identityBinding?.context.identityId),seq=useRef(0);
 const read=useCallback(async()=>{const n=++seq.current;setError(false);try{const r=await browserSettingsScope();if(seq.current===n){if(!r?.security)throw Error();setScope(r)}}catch{if(seq.current===n){setScope(null);setError(true)}}},[]);
 useEffect(()=>{setScope(null);void read();return()=>{seq.current++}},[read,active]);
 const display=async(v:boolean)=>{if(working||!scope)return;const n=++seq.current;setWorking(true);setError(false);try{const r=await browserSettingsScope(scope,v);if(seq.current===n){setScope(r);window.dispatchEvent(new Event("taomni:browser-download-display"))}}catch{if(seq.current===n){setScope(null);setError(true)}}finally{setWorking(false)}};
 return {scope,error,working,read,display};
}
type Data=ReturnType<typeof useSecurityScope>;
export function DownloadsSettings({data}:{data:Data}){
 const t=useT();return <div className="space-y-2"><label className="flex items-center gap-2"><input data-testid="browser-settings-show-completed" type="checkbox" checked={data.scope?.showCompleted??false} disabled={!data.scope||data.working} onChange={e=>void data.display(e.target.checked)}/>{t("browser.identityShowCompleted")}</label><p className="text-ui-small text-[var(--taomni-text-muted)]">{t("browserSettings.security.downloadScope")}</p></div>;
}
export function BrowserSecurityFacts({data}:{data:Data}){
 const t=useT(),report=data.scope?.security;
 const format=(k:string,v:unknown)=>t(`browserSettings.security.${k}${v===null||v===undefined?"Unknown":v}`);
 return <div data-testid="browser-security-report" data-platform={report?.platform} data-reputation={report?.safeBrowsing} className="space-y-2 text-ui-body">
 <Button data-testid="browser-security-refresh" onClick={()=>void data.read()}>{t("browserSettings.security.refresh")}</Button>
 {data.error&&<p role="status">{t("browserSettings.security.unavailable")}</p>}
 {report&&<><p className="text-ui-small">{t(report.platform==="preview"?"browserSettings.security.preview":"browserSettings.security.facts")}</p>
 <dl className="grid min-w-0 grid-cols-[minmax(6rem,1fr)_minmax(0,2fr)] gap-2">
 {([[t("browserSettings.security.engine"),report.engine??t("browserSettings.security.notRead")],[t("browserSettings.security.version"),report.engineVersion??t("browserSettings.security.notRead")],
 [t("browserSettings.security.sandbox"),format("state",report.observations.processSandbox)],[t("browserSettings.security.tracking"),format("state",report.observations.trackingPrevention)],
 [t("browserSettings.security.cookies"),format("cookie",report.observations.thirdPartyCookies)],[t("browserSettings.security.rtc"),format("rtc",report.observations.webRtcDisabled)],
 [t("browser.site.route"),t(report.routeState==="ready"&&report.routeMode!==undefined&&report.routeMode!==null?`browser.site.${report.routeMode==="none"?"direct":report.routeMode}`:report.routeState==="blocked"?"browser.site.blocked":report.routeState==="pending"?"browser.site.routePending":"browserSettings.security.notRead")],
 [t("browserSettings.security.safeBrowsing"),t(report.safeBrowsing==="requested"?"browserSettings.security.reputationRequested":report.safeBrowsing==="off"?"browserSettings.security.reputationOff":"browserSettings.security.systemUnverified")],[t("browserSettings.security.permissions"),t("browserSettings.security.systemManaged")],
 [t("browserSettings.security.isolated"),format("state",report.isolated)]] as string[][]).map(([k,v])=><div className="contents" key={k}><dt>{k}</dt><dd className="break-words" data-testid="browser-security-fact">{v}</dd></div>)}
 </dl><NativeInteractions report={report}/><NativeNetworkBoundaries report={report}/><p className="text-ui-small" data-testid="browser-engine-advice">{t("browserSettings.security.versionGuidance")}</p>{report.limitations.length>0&&<details><summary>{t("browserSettings.security.limits")}</summary><ul>{report.limitations.map(l=><li key={l.capability+l.detailId}>{l.capability}: {l.detailId}</li>)}</ul></details>}</>}</div>;
}
