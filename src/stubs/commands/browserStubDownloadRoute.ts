import type { BrowserAction, BrowserDownloadTask } from "../../lib/ipc/browser";
import { setDownloadOwner } from "./browserStubDownloadOwners";
import { browserError, emitDownloadDelta, nextId, saveState, type BrowserStubState } from "./browserStubState";

export function requestStubRoute(s:BrowserStubState, label:string, task:BrowserDownloadTask, op:"resume"|"retry") {
  const revision=s.routeRevision??0;
  const eligible=op==="resume"?task.state==="paused":["failed","cancelled","needsSource","restartRequired"].includes(task.state);
  if(!eligible||(s.offerMeta[task.id]?.routeRevision??0)===revision)return false;
  const quotes=s.routeQuotes??(s.routeQuotes={});
  const previous=s.decisions.find(d=>d.kind==="route"&&d.taskId===task.id);
  if(previous && quotes[previous.decisionId]?.revision===revision && quotes[previous.decisionId]?.until>Date.now())return true;
  if(previous){s.decisions=s.decisions.filter(d=>d!==previous);delete quotes[previous.decisionId];emitDownloadDelta(s,{removedDecisionId:previous.decisionId});}
  const decision={decisionId:nextId(s,"dec"),kind:"route",taskId:task.id,fileName:task.fileName,routeLabel:s.preferences.network.mode};
  setDownloadOwner(s,decision.decisionId,label);s.decisions.push(decision);
  quotes[decision.decisionId]={revision,op,until:Date.now()+120_000};saveState(s);emitDownloadDelta(s,{decision});return true;
}
export function answerStubRoute(s:BrowserStubState,label:string,id:string,choice:string):BrowserAction|null {
  const d=s.decisions.find(d=>d.decisionId===id);const q=s.routeQuotes?.[id];
  const t=s.downloads.find(t=>t.id===d?.taskId);
  if(!d||!q||!t||!["cancel","use-route"].includes(choice))throw browserError("STALE_OWNER",true,"decision-not-found");
  s.decisions=s.decisions.filter(v=>v!==d);delete s.routeQuotes![id];saveState(s);emitDownloadDelta(s,{removedDecisionId:id});
  if(choice==="cancel")return null;
  if(q.until<=Date.now())throw browserError("STALE_OWNER",true,"decision-expired");
  if(q.revision!==(s.routeRevision??0)){requestStubRoute(s,label,t,q.op);return null;}
  const meta=s.offerMeta[t.id]??(s.offerMeta[t.id]={existing:false});meta.routeRevision=q.revision;
  t.route=s.preferences.network.mode;t.routeChanged=true;saveState(s);
  return q.op==="resume"?{type:"download.resume",taskId:t.id}:{type:"download.retry",taskId:t.id};
}
