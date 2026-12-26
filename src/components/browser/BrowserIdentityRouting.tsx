import { useEffect,useState } from "react";
import { useT } from "../../lib/i18n";
import { browserRouteAnswer,browserRouteChoices,listenIdentityRebind,listenRouteChoice,type RouteChoice,type RouteSelector } from "../../lib/ipc/browserIdentity";
import { useBrowserStore } from "../../stores/browserStore";
import { Modal } from "../ui/Modal";
import { Button } from "../ui/Button";
export function BrowserIdentityRouting(){
  const binding=useBrowserStore(s=>s.identityBinding),directory=useBrowserStore(s=>s.identityDirectory);
  const [choices,setChoices]=useState<RouteChoice[]>([]),[busy,setBusy]=useState(false),[failed,setFailed]=useState(false);
  const t=useT();
  useEffect(()=>{if(binding?.windowLabel!=="main")return;let active=true;
    const refresh=()=>void browserRouteChoices().then(xs=>{if(active)setChoices(xs)}).catch(()=>{});
    const stops=[listenIdentityRebind(n=>{if(active)useBrowserStore.getState().acceptCoreIdentitySwitch(n)}),listenRouteChoice(refresh)];
    for(const pending of stops)void pending.catch(()=>{});
    refresh();return ()=>{active=false;for(const promise of stops)void promise.then(f=>f()).catch(()=>{})};
  },[binding?.windowLabel]);
  const choice=choices[0];if(!choice)return null;
  const decide=async(id?:string)=>{if(busy)return;setBusy(true);setFailed(false);
    try{await browserRouteAnswer(choice.token,id);setChoices(await browserRouteChoices())}catch{setFailed(true);setChoices(await browserRouteChoices().catch(()=>[]))}finally{setBusy(false)}};
  return <Modal title={t("browser.routeChoose")} testId="browser-route-choice" onCancel={()=>{if(!busy)void decide()}} initialFocus='[data-testid="browser-route-cancel"]'
      footer={<Button data-testid="browser-route-cancel" disabled={busy} onClick={()=>void decide()}>{t("browser.cancel")}</Button>}>
    <p>{t("browser.routeUnavailable",{host:choice.host})}</p>
    {directory?.identities.filter(i=>i.state==="active").map(i=><Button key={i.id} data-testid="browser-route-target" disabled={busy} data-identity-name={i.name} onClick={()=>void decide(i.id)}>{i.name}</Button>)}
    {failed&&<p role="alert">{t("browser.identityFailed")}</p>}
  </Modal>
}
export function IdentityRules(){
 const t=useT(),dir=useBrowserStore(s=>s.identityDirectory),binding=useBrowserStore(s=>s.identityBinding);
 const [kind,setKind]=useState<RouteSelector["kind"]>("exactHost"),[raw,setRaw]=useState(""),[target,setTarget]=useState(""),[failed,setFailed]=useState(false),[busy,setBusy]=useState(false);
 if(!dir)return null;
 const mutate=async(fn:()=>Promise<{accepted:boolean}>)=>{setBusy(true);setFailed(false);try{if(!(await fn()).accepted)throw Error();setRaw("")}catch{setFailed(true)}finally{setBusy(false)}};
 const who=target||binding?.context.identityId||dir.defaultId;
 return <details data-testid="browser-route-rules"><summary><span data-testid="browser-route-rules-label">{t("browser.routeRules")}</span></summary><p>{t("browser.routeOrder")}</p>
 {dir.rules?.map(r=><div key={r.id} data-testid="browser-route-row">
 <span>{r.selector.kind==="module"?r.selector.moduleId:r.selector.kind==="subdomain"?"*."+r.selector.suffix:r.selector.authority} → {dir.identities.find(i=>i.id===r.identityId)?.name??t("browser.identityUnavailable")}</span>
 <Button disabled={busy} data-testid="browser-route-remove" onClick={()=>void mutate(()=>useBrowserStore.getState().applyIdentityAction({type:"removeRule",ruleId:r.id}))}>{t("browser.routeRemove")}</Button></div>)}
 <label className="browser-dialog-field"><span>{t("browser.routeMatch")}</span><select data-testid="browser-route-kind" value={kind} onChange={e=>setKind(e.target.value as RouteSelector["kind"])}>
 <option value="exactHost">{t("browser.routeExact")}</option><option value="subdomain">{t("browser.routeSubdomain")}</option><option value="module">{t("browser.routeModule")}</option></select></label>
 <label className="browser-dialog-field"><span>{t("browser.routePattern")}</span><input data-testid="browser-route-pattern" value={raw} onChange={e=>setRaw(e.target.value)}/></label>
 <label className="browser-dialog-field"><span>{t("browser.routeIdentity")}</span><select data-testid="browser-route-identity" value={who} onChange={e=>setTarget(e.target.value)}>{dir.identities.filter(i=>i.state==="active").map(i=><option key={i.id} value={i.id}>{i.name}</option>)}</select></label>
 <Button data-testid="browser-route-save" disabled={busy||!raw.trim()} onClick={()=>void mutate(()=>useBrowserStore.getState().applyIdentityAction({type:"putRule",identityId:who,selector:kind==="module"?{kind,moduleId:raw}:kind==="subdomain"?{kind,suffix:raw}:{kind,authority:raw}}))}>{t("browser.routeSave")}</Button>
 {failed&&<p role="alert" data-testid="browser-route-error">{t("browser.routeFailed")}</p>}</details>
}
