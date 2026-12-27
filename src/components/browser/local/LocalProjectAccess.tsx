import {useState} from "react";
import {useT} from "../../../lib/i18n";
import {isTauriRuntime} from "../../../lib/runtime";
import {projectPick,type ProjectRow} from "../../../lib/ipc/browserProjects";
import {useBrowserStore} from "../../../stores/browserStore";
/** The renderer never submits a folder path. It may ask the OS for a picker
 * tied to the current mount and document, not confer directory authority. */
export function LocalProjectAccess({tabId,token,temporary,project}:{tabId:string;token?:string;temporary:boolean;project?:ProjectRow}){
 const t=useT(),[busy,setBusy]=useState(false),[failed,setFailed]=useState(false);
 const privateMode=useBrowserStore(s=>s.identityBinding?.context.kind==="private");
 const native=isTauriRuntime();
 async function pick(remember:boolean){const {leaseId,epoch}=useBrowserStore.getState();if(!leaseId||epoch==null||!token)return;setBusy(true);setFailed(false);
 try{await projectPick({tabId,token,leaseId,epoch},remember)}catch{setFailed(true)}finally{setBusy(false)}}
 return <div className="flex flex-wrap items-center gap-2 text-ui-small" data-testid="html-read-access" data-scope={temporary?"single":project?"project":"associated"}>
   <span>{temporary?t("html.readSingle"):project?t("html.readProject",{path:project.path}):t("html.readAssociated")}</span>
   {project&&<span>{t(project.remembered?"html.projectRemembered":"html.projectThisPreview")}</span>}
   {!temporary&&<><button className="fv-button" type="button" data-testid="html-project-once" disabled={!native||busy||!token} onClick={()=>void pick(false)}>{t("html.projectOnce")}</button>
     {!privateMode&&<button className="fv-button" type="button" data-testid="html-project-remember" disabled={!native||busy||!token} onClick={()=>void pick(true)}>{t("html.projectRemember")}</button>}
     {!native&&<span>{t("html.projectDesktop")}</span>}</>}
   {failed&&<span role="alert">{t("html.projectFailed")}</span>}
 </div>;
}
