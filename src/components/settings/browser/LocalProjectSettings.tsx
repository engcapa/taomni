import {useState} from "react";
import {useT} from "../../../lib/i18n";
import {isTauriRuntime} from "../../../lib/runtime";
import {projectPick,projectList,projectRevoke,type ProjectRow} from "../../../lib/ipc/browserProjects";
export function LocalProjectSettings(){
 const t=useT(),native=isTauriRuntime(),[rows,setRows]=useState<ProjectRow[]|null>(null),[busy,setBusy]=useState(false),[failed,setFailed]=useState(false);
 const run=async(action?:()=>Promise<unknown>)=>{setBusy(true);setFailed(false);try{if(action)await action();setRows(await projectList())}catch{setFailed(true);setRows(null)}finally{setBusy(false)}};
 return <section data-testid="browser-project-settings" className="mb-3 grid gap-2">
  <h4>{t("html.projectSettings")}</h4><p>{t("html.projectScopeHint")}</p>
  <div className="flex flex-wrap gap-2"><button data-testid="browser-project-list" type="button" className="taomni-btn" disabled={!native||busy} onClick={()=>void run()}>{t("html.projectList")}</button>
  <button data-testid="browser-project-add" type="button" className="taomni-btn" disabled={!native||busy} onClick={()=>void run(()=>projectPick(null,true))}>{t("html.projectRemember")}</button></div>
  {!native&&<span data-testid="browser-project-unavailable">{t("html.projectDesktop")}</span>}
  {failed&&<span role="alert">{t("html.projectFailed")}</span>}
  {rows?.length===0&&<span data-testid="browser-project-empty">{t("html.projectEmpty")}</span>}
  {rows?.map(r=><div key={r.id} data-testid="browser-project-row" className="flex flex-wrap items-center gap-2"><span>{r.path} · {t(r.remembered?"html.projectRemembered":"html.projectThisPreview")}</span><button className="taomni-btn" type="button" disabled={busy} data-testid="browser-project-revoke" onClick={()=>void run(()=>projectRevoke(r.id))}>{t("html.projectRevoke")}</button></div>)}
 </section>;
}
