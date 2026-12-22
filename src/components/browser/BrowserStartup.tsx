import {useCallback,useEffect,useState} from "react";
import {useT} from "../../lib/i18n";
import {browserIdentityStartup,type BrowserStartupMode,type IdentityDirectorySnapshot} from "../../lib/ipc/browserIdentity";
import {useBrowserStore} from "../../stores/browserStore";
import {Modal} from "../ui/Modal";
import {Button} from "../ui/Button";

export function StartupPreference({directory}:{directory:IdentityDirectorySnapshot}){
 const t=useT();const [busy,setBusy]=useState(false),[error,setError]=useState(false);
 const change=async(mode:BrowserStartupMode)=>{setBusy(true);setError(false);try{if(!(await useBrowserStore.getState().applyIdentityAction({type:"setStartup",mode},{expectedRevision:directory.revision})).accepted)setError(true)}catch{setError(true)}finally{setBusy(false)}};
 return <label className="browser-dialog-field"><span>{t("browser.startupLabel")}</span>
 <select data-testid="browser-startup-preference" value={directory.startup??"ask"} disabled={busy} onChange={e=>void change(e.target.value as BrowserStartupMode)}>
 {(["ask","newTab","autoRestore","chooseIdentity"] as const).map(k=><option key={k} value={k}>{t(`browser.startup_${k}`)}</option>)}</select>
 {error&&<span role="alert">{t("browser.identityFailed")}</span>}</label>
}
export function BrowserStartup(){
 const t=useT();const binding=useBrowserStore(s=>s.identityBinding),directory=useBrowserStore(s=>s.identityDirectory);
 const [effect,setEffect]=useState<"none"|"choose"|"blocked">("none"),[busy,setBusy]=useState(false),[error,setError]=useState(false);
 const call=useCallback(async(dismiss=false)=>{if(!binding||binding.windowLabel!=="main"||binding.context.kind!=="regular")return;
     const result=await browserIdentityStartup(binding.leaseId,binding.epoch,dismiss);if(useBrowserStore.getState().leaseId===binding.leaseId)setEffect(result);
 },[binding]);
 useEffect(()=>{setEffect("none");setError(false);void call().catch(()=>{})},[call]);
 const cancel=async()=>{setBusy(true);try{await call(true);setEffect("none")}catch{setError(true)}finally{setBusy(false)}};
 if(effect==="blocked")return <aside role="status" data-testid="browser-startup-blocked">{t("browser.startupBlocked")}
   <Button disabled={busy} data-testid="browser-startup-retry" onClick={()=>{setBusy(true);void call().catch(()=>setError(true)).finally(()=>setBusy(false))}}>{t("browser.startupRetry")}</Button>
   <Button disabled={busy} onClick={()=>void cancel()}>{t("browser.cancel")}</Button>{error&&<span role="alert">{t("browser.identityFailed")}</span>}</aside>;
 if(effect!=="choose"||!directory)return null;
 return <Modal title={t("browser.startup_chooseIdentity")} testId="browser-startup-dialog" initialFocus='[data-testid="browser-startup-cancel"]' onCancel={()=>{if(!busy)void cancel()}}
   footer={<Button disabled={busy} data-testid="browser-startup-cancel" onClick={()=>void cancel()}>{t("browser.startupBlank")}</Button>}>
   <p>{t("browser.startupNoOtherRestore")}</p>{directory.identities.filter(x=>x.state==="active").map(x=><Button key={x.id} disabled={busy} data-testid="browser-startup-option" data-identity-name={x.name}
    onClick={async()=>{setBusy(true);setError(false);try{if(x.id===binding?.context.identityId){await call(true)}else if(!await useBrowserStore.getState().activateIdentity(x.id))throw Error("identity");setEffect("none")}catch{setError(true)}finally{setBusy(false)}}}>{x.name}</Button>)}
   {error&&<p role="alert">{t("browser.identityFailed")}</p>}
 </Modal>
}
