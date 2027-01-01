import { useEffect, useRef, useState } from "react";
import { ConfirmDialog } from "../../../src-tauri/crates/taomni-plugin-api/frontend/ui/ConfirmDialog";
import type { IndependentProxyProps } from "../../../src-tauri/crates/taomni-plugin-api/frontend/browserProxy";
import { independentProxy } from "../../lib/browserProxy";
import { useLocale } from "../../lib/i18n";
import type { AppProxyConfig } from "../../lib/ipc/proxy";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";
import { AppProxyPanel } from "./AppProxyPanel";

export function BrowserProxyEditor({ name, target, review, close }: IndependentProxyProps) {
  const zh = useLocale().locale.startsWith("zh");
  const [owner, setOwner] = useState<ReturnType<typeof independentProxy>>();
  const [draft, setDraft] = useState<AppProxyConfig>();
  const [error, setError] = useState<"open" | "save" | "vault">();
  const [pending, setPending] = useState(false);
  const [confirm, setConfirm] = useState(false);
  const [busy, setBusy] = useState(false);
  const [attempt, retry] = useState(0);
  const changed = useRef(false);
  const running = useRef(false);
  const binding = JSON.stringify(target);
  useEffect(() => {
    const client = independentProxy(target);
    setOwner(client);
    setDraft(undefined);
    setError(undefined);
    setBusy(false);
    setPending(false);
    running.current = false;
    changed.current = false;
    client.open().then(value => {
      if (!client.signal.aborted) setDraft(value);
    }).catch(cause => {
      if (!client.signal.aborted) setError(String(cause) === "browser-proxy-vault" ? "vault" : "open");
    });
    return client.close;
  }, [binding, attempt]);

  function cancel() {
    if (running.current) return;
    if (pending || changed.current) setConfirm(true);
    else close(false);
  }

  async function submit() {
    if (running.current || !owner || !draft || pending) return;
    running.current = true;
    setBusy(true);
    setError(undefined);
    try {
      if (await owner.commit(draft, review) && !owner.signal.aborted) close(true);
    } catch {
      if (!owner.signal.aborted) setError("save");
    } finally {
      if (!owner.signal.aborted) {
        running.current = false;
        setBusy(false);
      }
    }
  }

  const valid = draft && (draft.mode === "session" ?
    Boolean(draft.sessionChange ?? draft.hasSession) :
    Boolean(draft.host.trim() && draft.port >= 1 && draft.port <= 65535 && Number.isInteger(draft.port)));
  return <>
    <Modal title={(zh ? "身份代理" : "Identity proxy") + " · " + name}
      initialFocus='[data-testid="bv2-bound-cancel"]' testId="bv2-bound-editor" onCancel={cancel}
      footer={<>
        <Button data-testid="bv2-bound-cancel" disabled={busy} onClick={cancel}>{zh ? "取消" : "Cancel"}</Button>
        {draft ? <Button data-testid="bv2-bound-save" variant="primary" disabled={!valid || pending}
          busy={busy} onClick={() => void submit()}>{zh ? "复核并保存" : "Review and save"}</Button> :
          error && <Button data-testid="bv2-bound-retry" onClick={() => retry(n => n + 1)}>{zh ? "重试" : "Retry"}</Button>}
      </>}>
      <p className="text-ui-small mb-2">{zh ? "仅用于此身份。手动凭据保存在本机，已有会话的修改会影响此代理。测试连接不会保存草稿。" :
        "Only this identity uses this setting. Manual credentials stay on this device. Edits to a shared session affect its proxy. Testing does not save the draft."}</p>
      {draft && owner ? <fieldset disabled={busy} className="min-w-0">
        <AppProxyPanel value={draft} testIdPrefix="bv2-bound" testButtonTestId="bv2-bound-test"
          operations={owner.operations} onDraft={next => {
            if (owner.signal.aborted || running.current) return;
            changed.current = true;
            setDraft(next);
            setError(undefined);
          }} onPendingPassword={setPending} />
      </fieldset> : !error && <p role="status">{zh ? "正在读取代理…" : "Loading proxy…"}</p>}
      {pending && <p role="status">{zh ? "请先暂存或清空输入的密码。" : "Stage the password or clear the field before saving."}</p>}
      {error && <p role="alert" data-testid="bv2-bound-error">{
        error === "vault" ? (zh ? "请先解锁凭据库，再重试。" : "Unlock the Vault and retry.") :
          error === "open" ? (zh ? "无法打开编辑器，请检查身份和设置。" : "Check this identity and reopen the editor.") :
          (zh ? "未能确认保存。请检查草稿或重新读取当前设置。" : "Could not confirm the save. Check the draft or reload current settings.")
      }</p>}
    </Modal>
    {confirm && <ConfirmDialog danger title={zh ? "放弃未保存的代理？" : "Discard unsaved proxy changes?"}
      message={name} confirmLabel={zh ? "放弃" : "Discard"} cancelLabel={zh ? "继续编辑" : "Keep editing"}
      onConfirm={() => close(false)} onCancel={() => setConfirm(false)} />}
  </>;
}
