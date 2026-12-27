import {useState} from "react";
import {useT} from "../../../lib/i18n";
import {previewNetworkOrigin} from "../../../lib/ipc/browserProjects";
import {useBrowserStore} from "../../../stores/browserStore";
import {isTauriRuntime} from "../../../lib/runtime";

/** Only a confirmed Core snapshot with a fresh token changes the displayed scope. */
export function LocalNetworkAccess({tabId,token,temporary,origin}:{tabId:string;token?:string;temporary:boolean;origin?:string}) {
  const t=useT(), [draft,setDraft]=useState(""),[busy,setBusy]=useState(false),[failed,setFailed]=useState(false);
  const native=isTauriRuntime();
  const change=async (requested:string|null)=>{
    const {leaseId,epoch}=useBrowserStore.getState();
    if(!native||busy||temporary||!leaseId||epoch==null||!token)return;
    setBusy(true);setFailed(false);
    try{await previewNetworkOrigin({leaseId,epoch,tabId,token},requested);}
    catch{setFailed(true);}finally{setBusy(false);}
  };
  return <details className="text-ui-small" data-testid="html-network-scope">
    <summary>{t("html.localGateTitle")}</summary>
    <p>{native?t("html.localGate"):t("html.projectDesktop")}</p>
    <p data-testid="html-network-origin-current">{origin??t("html.noDevOrigin")}</p>
    {!temporary&&<form onSubmit={e=>{e.preventDefault();if(draft.trim())void change(draft.trim());}}>
      <label>{t("html.devOrigin")} <input data-testid="html-network-origin-input" className="taomni-input" type="text" autoComplete="off" maxLength={512}
        value={draft} onKeyDown={e=>{if(e.key==="Enter"&&(e.nativeEvent.isComposing||e.keyCode===229))e.preventDefault();}} disabled={!native||busy||!token} onChange={e=>setDraft(e.target.value)}/></label>
      <button type="submit" className="fv-button" data-testid="html-network-origin-review" disabled={!native||busy||!token||!draft.trim()}>{t("html.reviewDevOrigin")}</button>
      {origin&&<button type="button" className="fv-button" data-testid="html-network-origin-revoke" disabled={!native||busy||!token}
        onClick={()=>void change(null)}>{t("html.revokeDevOrigin")}</button>}
    </form>}
    {failed&&<p role="alert">{t("html.failedDevOrigin")}</p>}
  </details>;
}
