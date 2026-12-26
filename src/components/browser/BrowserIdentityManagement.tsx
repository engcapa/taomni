import {Modal} from "../ui/Modal";
import { useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { browserIdentityCleanup, browserIdentityImpact, type IdentityAction, type IdentityDirectorySnapshot, type IdentityImpact } from "../../lib/ipc/browserIdentity";
import { useBrowserStore } from "../../stores/browserStore";
import { Button } from "../ui/Button";

type Operation = "disable" | "delete";
type ManagementState =
  | { kind: "idle" | "working" }
  | { kind: "review"; impact: IdentityImpact; op: Operation; revision: number; id: string; submitting: boolean };

/** Destructive actions require an explicit, fresh Core impact review; no
 * mutation occurs when the review is opened, canceled or dismissed. */
export function IdentityManagement({ directory }: { directory: IdentityDirectorySnapshot }) {
  const t = useT();
  const [id, setId] = useState("");
  const entry = directory.identities.find(x=>x.id===id);
  const [name,setName]=useState(""), [color,setColor]=useState(""), [avatar,setAvatar]=useState("");
  const [state, setState] = useState<ManagementState>({ kind: "idle" });
  const [error, setError] = useState(false);
  const review = state.kind === "review" ? state : null;
  const busy = state.kind === "working" || Boolean(review?.submitting);
  const opener=useRef<HTMLElement|null>(null), first=useRef<HTMLSelectElement>(null);
  const restoreFallback = () => requestAnimationFrame(() => {
    if (!opener.current?.isConnected) first.current?.focus();
  });
  const run = async (fn: () => Promise<void>) => {
    if (busy) return;
    setState(review ? { ...review, submitting: true } : { kind: "working" });
    setError(false);
    try { await fn(); } catch { setError(true); } finally {
      setState({ kind: "idle" });
      if (review) restoreFallback();
    }
  };
  const apply=async(action:IdentityAction,impactToken?:string,expectedRevision=directory.revision)=>{
    const res=await useBrowserStore.getState().applyIdentityAction(action,{expectedRevision,impactToken});
    if(!res.accepted)throw Error("conflict");
  };
  const choose=(value:string)=>{setId(value);setState({kind:"idle"});setError(false);const e=directory.identities.find(x=>x.id===value);setName(e?.name??"");setColor(e?.color??"");setAvatar(e?.avatarRef??"")};
  const prepare = async (op: Operation, source: HTMLElement) => {
    if (busy || review) return;
    opener.current = source;
    const revision = directory.revision;
    setState({ kind: "working" });
    setError(false);
    try {
      const impact = await browserIdentityImpact(id, op);
      // Mount the alert and enable its safe initial action in the same render.
      // A native dialog's initial focus cannot target a still-disabled Cancel.
      setState({ kind: "review", impact, op, revision, id, submitting: false });
    } catch {
      setState({ kind: "idle" });
      setError(true);
    }
  };
  const quit = () => { setState({kind:"idle"}); restoreFallback(); };
  return <details data-testid="browser-identity-management"><summary>{t("browser.identityManage")}</summary>
    <label className="browser-dialog-field"><span>{t("browser.identitySelect")}</span><select ref={first} disabled={busy||!!review} data-testid="browser-manage-target" value={id} onChange={e=>choose(e.target.value)}>
      <option value="">{t("browser.identitySelect")}</option>{directory.identities.map(e=><option value={e.id} key={e.id}>{e.name}</option>)}</select></label>
    {entry&&<div hidden={!!review}>
      <label className="browser-dialog-field"><span>{t("browser.identityEditName")}</span><input data-testid="browser-manage-name" value={name} maxLength={64} onChange={e=>setName(e.target.value)}/></label>
      <label className="browser-dialog-field"><span>{t("browser.identityColor")}</span><select data-testid="browser-manage-color" value={color} onChange={e=>setColor(e.target.value)}><option value="">{t("browser.identityNone")}</option>{["blue","green","purple","orange"].map(x=><option key={x} value={x}>{t(`browser.identityColor_${x}` as "browser.identityColor_blue")}</option>)}</select></label>
      <label className="browser-dialog-field"><span>{t("browser.identityAvatar")}</span><select data-testid="browser-manage-avatar" value={avatar} onChange={e=>setAvatar(e.target.value)}><option value="">{t("browser.identityNone")}</option>{["person","work","home"].map(x=><option key={x} value={x}>{t(`browser.identityAvatar_${x}` as "browser.identityAvatar_person")}</option>)}</select></label>
      <Button disabled={busy||!name.trim()} data-testid="browser-manage-save" onClick={()=>void run(()=>apply({type:"edit",identityId:id,name:name.trim(),avatarRef:avatar,color}))}>{t("browser.identitySave")}</Button>
      <Button disabled={busy||entry.isDefault||entry.state!=="active"} data-testid="browser-manage-default" onClick={()=>void run(()=>apply({type:"setDefault",identityId:id}))}>{t("browser.identityMakeDefault")}</Button>
      {entry.state==="active"?<Button disabled={busy} data-testid="browser-manage-disable" onClick={e=>void prepare("disable",e.currentTarget)}>{t("browser.identityDisable")}</Button>:<Button disabled={busy} data-testid="browser-manage-enable" onClick={()=>void run(()=>apply({type:"enable",identityId:id}))}>{t("browser.identityEnable")}</Button>}
      <Button disabled={busy} data-testid="browser-manage-delete" onClick={e=>void prepare("delete",e.currentTarget)}>{t("browser.identityDelete")}</Button>
    </div>}
    {review&&<Modal role="alertdialog" testId="browser-manage-review" title={t(review.op==="delete"?"browser.identityDelete":"browser.identityDisable")+": "+entry?.name}
        initialFocus='[data-testid="browser-manage-cancel"]' returnFocus={opener.current} onCancel={()=>{if(!busy)quit()}} footer={<>
      <button type="button" data-testid="browser-manage-cancel" disabled={busy} onClick={quit}>{t("browser.cancel")}</button>
      <Button data-testid="browser-manage-confirm" disabled={busy||!review.impact.canCommit||directory.revision!==review.revision} onClick={()=>void run(()=>apply({type:review.op,identityId:review.id},review.impact.token,review.revision))}>{t("browser.identityConfirm")}</Button>
      </>}>
      <p>{t("browser.identityImpactSummary",{windows:review.impact.windows,tabs:review.impact.tabs,drafts:review.impact.addressDrafts,local:review.impact.localDocuments,downloads:review.impact.unfinishedDownloads,guarded:review.impact.guardedPages,rules:review.impact.rules})}</p>
      <p>{t(review.op==="delete"?"browser.identityDeleteEffect":"browser.identityDisableEffect")}</p>
      {(!review.impact.canCommit||review.revision!==directory.revision)&&<p role="status">{t("browser.identityResolveFirst")}</p>}
    </Modal>}
    {directory.cleanupPending?.map(key=><Button key={key} data-testid="browser-manage-cleanup" disabled={busy} onClick={()=>void run(async()=>{await browserIdentityCleanup(key);await useBrowserStore.getState().refreshIdentityList()})}>{t("browser.identityRetryCleanup")}</Button>)}
    {error&&<p role="alert" data-testid="browser-manage-error">{t("browser.identityImpactError")}</p>}
  </details>
}
