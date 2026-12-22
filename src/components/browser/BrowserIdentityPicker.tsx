import { useEffect, useRef, useState } from "react";
import { Check, UserRound, EyeOff } from "lucide-react";
import { isTauriRuntime } from "../../lib/runtime";
import { useT } from "../../lib/i18n";
import {browserIdentityReopen,browserPrivateOpen,browserPrivateCleanupStatus} from "../../lib/ipc/browserIdentity";
import { selectActiveTab,useBrowserStore } from "../../stores/browserStore";
import { Modal } from "../ui/Modal";
import { IdentityCopyOptions, noCopy } from "./BrowserIdentityCopyOptions";
import { BrowserModulePermissions } from "./BrowserModulePermissions";
import { StartupPreference } from "./BrowserStartup";
import { IdentityManagement } from "./BrowserIdentityManagement";
import { IdentityRules } from "./BrowserIdentityRouting";
import { Button } from "../ui/Button";

/** Ids come from the Core directory, never from an address or typed path. */
export function BrowserIdentityPicker() {
  const t=useT();
  const directory=useBrowserStore(s=>s.identityDirectory);
  const binding=useBrowserStore(s=>s.identityBinding);
  const tab=useBrowserStore(selectActiveTab);
  const pending=useBrowserStore(s=>s.identitySwitch);
  const active=directory?.identities.find(i=>i.id===binding?.context.identityId);
  const [open,setOpen]=useState(false);
  const [name,setName]=useState("");
  const [copy,setCopy]=useState(noCopy);
  const [busy,setBusy]=useState(false);
  const [error,setError]=useState(false);
  const [preview,setPreview]=useState(false);
  const [cleanupPending,setCleanupPending]=useState(false);
  useEffect(()=>{let live=true;if(open && isTauriRuntime() && binding?.windowLabel==="main")void browserPrivateCleanupStatus().then(p=>{if(live)setCleanupPending(p)}).catch(()=>{});return()=>{live=false};},[open,binding?.windowLabel]);
  const button=useRef<HTMLButtonElement>(null);
  const detached=binding?.windowLabel!=="main";
  const close=()=>{setOpen(false);setName("");setCopy(noCopy);setError(false);setPreview(false);button.current?.focus()};
  useEffect(()=>{if(!binding)setOpen(false)},[binding]);
  const run=async(fn:()=>Promise<boolean>,dismiss=false)=>{
    if(busy||pending)return;
    setError(false);setBusy(true);
    try{
      if(!await fn()){setError(true);return}
      if(dismiss)close();else setName("");
    }catch{setError(true)}finally{setBusy(false)}
  };
  const select=(id:string)=>void run(async()=>!!await useBrowserStore.getState().activateIdentity(id),true);
  if(binding?.context.kind==="private")return <div className="browser-identity-chip" role="group" aria-label={t("browser.privateLabel")}><span data-testid="browser-private-badge" className="browser-private-badge" title={t("browser.privateLabel")}><EyeOff size={16} aria-hidden="true"/><span>{t("browser.privateLabel")}</span></span><Button data-testid="browser-private-new" disabled={busy} onClick={()=>void run(async()=>{await browserPrivateOpen();return true})}>{t("browser.privateNew")}</Button>{error&&<span role="alert">{t("browser.identityFailed")}</span>}</div>;
  return <>
    <button type="button" ref={button} className="browser-identity-chip" data-testid="browser-identity"
      aria-haspopup="dialog" aria-expanded={open} disabled={!active||detached}
      title={detached?t("browser.identityFixed"):t("browser.identities")}
      aria-label={`${t("browser.identities")}: ${active?.name??t("browser.identityUnavailable")}`}
      onClick={()=>{setOpen(true);setError(false)}}>
      <UserRound size={16} aria-hidden="true"/><span>{active?.name??t("browser.identityUnavailable")}</span>
    </button>
    {open&&directory&&<Modal title={t("browser.identities")} testId="browser-identity-dialog"
      initialFocus='[data-testid="browser-identity-current"]' onCancel={()=>{if(!busy)close()}}
      footer={<Button data-testid="browser-identity-close" disabled={busy} onClick={close}>{t("browser.cancel")}</Button>}>
      <div className="browser-dialog-form">
        <p>{t("browser.identitySeparation")}</p>
        {directory.identities.map(i=><div key={i.id}><Button
          data-testid={i.id===active?.id?"browser-identity-current":"browser-identity-option"}
          data-identity-name={i.name} aria-pressed={i.id===active?.id}
          disabled={busy||i.state!=="active"} onClick={()=>select(i.id)}>
          {i.id===active?.id&&<Check size={15} aria-hidden="true"/>}{i.name}
          {i.state!=="active"&&` (${t("browser.identityDisabled")})`}
        </Button>
          {i.id!==active?.id&&tab?.kind==="web"&&tab.committedUrl&&<Button disabled={busy||i.state!=="active"} data-testid="browser-identity-reopen" data-identity-name={i.name}
            onClick={()=>void run(async()=>{const current=useBrowserStore.getState();if(!current.leaseId)return false;await browserIdentityReopen({leaseId:current.leaseId,epoch:current.epoch,tabId:tab.id,identityId:i.id});return true},true)}>{t("browser.identityReopen")}</Button>}
        </div>)}
        <label className="browser-dialog-field"><span>{t("browser.identityName")}</span>
          <input data-testid="browser-identity-name" maxLength={64} value={name} onChange={e=>setName(e.target.value)}/>
        </label>
        <Button data-testid="browser-private-new" disabled={busy} onClick={()=>{if(!isTauriRuntime()){setPreview(true);return}void run(async()=>{await browserPrivateOpen();return true},true)}}>{t("browser.privateNew")}</Button>
        {cleanupPending&&<div role="status"><p>{t("browser.privateCleanupPending")}</p><Button data-testid="browser-private-cleanup-retry" disabled={busy} onClick={()=>void run(async()=>{const remains=await browserPrivateCleanupStatus(true);setCleanupPending(remains);return !remains})}>{t("browser.panelRetry")}</Button></div>}
        {preview&&<p role="status" data-testid="browser-private-unavailable">{t("browser.privatePreview")}</p>}
        <BrowserModulePermissions directory={directory}/>
        <IdentityCopyOptions value={copy} onChange={setCopy} disabled={busy}/>
        <Button data-testid="browser-identity-create" disabled={!name.trim()||busy} onClick={()=>void run(async()=>{
          const result=await useBrowserStore.getState().applyIdentityAction(Object.values(copy).some(Boolean)?{type:"createFromCurrent",name:name.trim(),copy}:{type:"create",name:name.trim()});
          if(result.accepted)setCopy(noCopy);
          return result.accepted;
        })}>{t("browser.identityCreate")}</Button>
        <StartupPreference directory={directory} />
        <IdentityManagement directory={directory} />
        <IdentityRules />
        {error&&<p role="alert" data-testid="browser-identity-error">{t("browser.identityFailed")}</p>}
      </div>
    </Modal>}
  </>;
}
