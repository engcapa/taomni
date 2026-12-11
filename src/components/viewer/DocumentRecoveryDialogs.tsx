import { useEffect, useId, useRef, useState } from "react";
import { writeText } from "../../lib/clipboard";
import type { DocumentBackupList, DocumentDraftEntry, DocumentDraftVersion, DocumentEditLease } from "../../lib/openFile/documentEdit";
import { editDocumentError } from "../../lib/openFile/documentEdit";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";
import { useViewerLabels } from "./viewerLabels";

type RecoveryView = "backups" | "drafts";

interface RecoveryProps {
  name: string;
  path: string;
  lease: DocumentEditLease;
  entries?: DocumentDraftEntry[];
  returnFocus: HTMLElement | null;
  onClose: () => void;
  saveCopy: (bytes: Uint8Array) => Promise<string | null>;
  preserveEdits: () => Promise<void>;
  reload: () => void;
  openReadOnly: (blob: Blob) => Promise<void>;
  resume: (blob: Blob, version: DocumentDraftVersion) => void;
}

export function DocumentRecoveryDialogs(props: RecoveryProps & { view: RecoveryView }) {
  return props.view === "backups" ? <BackupRecovery {...props} /> : <DraftRecovery {...props} />;
}

function BackupRecovery({ name, path, lease, returnFocus, onClose, saveCopy, preserveEdits, reload }: RecoveryProps) {
  const label = useViewerLabels();
  const id = useId();
  const [list, setList] = useState<DocumentBackupList>();
  const [selected, setSelected] = useState("");
  const [confirmation, setConfirmation] = useState(false);
  const [feedback, setFeedback] = useState("");
  const action = useRecoveryAction();
  const requestId = useRef<string | null>(null);
  const backup = lease.backup!;
  const version = list?.versions.find((entry) => entry.id === selected);
  const blocked = list?.recoveryError || (list && list.currentDigest !== lease.baseline.digest
    ? label("磁盘版本已变化。请重新读取文件。", "The disk version changed. Reload the document.") : "");
  useEffect(() => {
    let current = true;
    void backup.list().then((next) => {
      if (!current) return;
      setList(next);
      setSelected(next.versions[0]?.id ?? "");
    }).catch((error) => { if (current) action.report(error); });
    return () => { current = false; };
  }, [backup, action.report]);

  function prepare() {
    void action.run("prepare", async () => {
      const latest = await backup.list();
      setList(latest);
      if (latest.recoveryError || latest.currentDigest !== lease.baseline.digest
        || !latest.versions.some((entry) => entry.id === selected)) return;
      requestId.current = crypto.randomUUID();
      setConfirmation(true);
    });
  }

  function restore() {
    if (!list || !version || !requestId.current) return;
    const request = requestId.current;
    void action.run("restore", async () => {
      await preserveEdits();
      const receipt = await backup.restore(version.id, list.currentDigest, request);
      if (receipt.requestId !== request || receipt.digest !== version.oldDigest) {
        throw new Error(label("恢复回执与所选版本不符。", "The restore acknowledgement differs from the selected version."));
      }
      reload();
    });
  }

  return <Modal title={label("恢复上一版本", "Restore previous version")} testId="document-backup-recovery"
    initialFocus='[data-testid="document-recovery-cancel"]' returnFocus={returnFocus}
    onCancel={() => { if (!action.busy) onClose(); }} footer={<>
      <Button data-testid="document-backup-copy" disabled={!version || !!action.busy}
        busy={action.busy === "copy"} onClick={() => void action.run("copy", async () => {
          const saved = await saveCopy(await backup.read(selected));
          if (saved) setFeedback(label(`已另存 ${saved}`, `Saved copy ${saved}`));
        })}>{label("另存该备份…", "Save backup copy…")}</Button>
      <Button data-testid="document-recovery-cancel" disabled={!!action.busy}
        onClick={onClose}>{label("取消", "Cancel")}</Button>
      {blocked && <Button disabled={!!action.busy} onClick={() => void action.run("reload", async () => {
        await preserveEdits();
        reload();
      })}>{label("重新读取", "Reload document")}</Button>}
      <Button variant="primary" data-testid="document-backup-restore" aria-describedby={`${id}-status`}
        disabled={!version || !!blocked || !!action.busy}
        busy={action.busy === "restore"} onClick={confirmation ? restore : prepare}>
        {confirmation ? label("恢复并重新打开", "Restore and reopen") : label("恢复", "Restore")}
      </Button>
    </>}>
    <p>{name}</p>
    <details><summary>{label("文件路径", "File path")}</summary><p tabIndex={0}>{path}</p></details>
    {list && <p>{label("当前磁盘版本", "Current disk version")} · {versionLabel(list.modifiedAt, list.currentDigest)}</p>}
    <fieldset disabled={!!action.busy}>
      <legend>{label("原件备份", "Original backups")}</legend>
      {list?.versions.map((entry) => <label className="block" key={entry.id}>
        <input type="radio" name={id} className="mr-2" value={entry.id} checked={selected === entry.id}
          onChange={() => { setSelected(entry.id); setConfirmation(false); }} />
        {versionLabel(entry.preparedAt, entry.oldDigest)}
      </label>)}
    </fieldset>
    {version && <p>{label("将恢复的版本", "Version to restore")} · {versionLabel(version.previousModifiedAt, version.oldDigest)}</p>}
    <p id={`${id}-status`} role="status">{blocked || (confirmation
      ? label("恢复会覆盖当前磁盘文件，当前未保存草稿保留为草稿。",
        "Restoring replaces the current disk file. Unsaved edits are retained as a draft.")
      : list?.versions.length
        ? label("恢复后本窗口重新打开并校验文件，其它窗口保留各自的版本。",
          "This window reopens and verifies the restored file. Other windows keep their existing versions.")
        : list ? label("此文件还没有备份。", "There are no backups for this document.")
          : label("正在读取备份…", "Reading backups…"))}</p>
    {feedback && <p role="status">{feedback}</p>}
    {action.error && <p role="alert">{action.error}</p>}
  </Modal>;
}

function DraftRecovery({ name, lease, entries: initial, returnFocus, onClose, saveCopy, preserveEdits, openReadOnly, resume }: RecoveryProps) {
  const label = useViewerLabels();
  const id = useId();
  const drafts = lease.drafts!;
  const [entries, setEntries] = useState(initial);
  const [selected, setSelected] = useState(initial?.[0]?.draftId ?? "");
  const [discard, setDiscard] = useState(false);
  const [feedback, setFeedback] = useState("");
  const action = useRecoveryAction();
  const entry = entries?.find((item) => item.draftId === selected);
  const version = entry?.version;
  const current = version?.baseDigest === lease.baseline.digest;
  useEffect(() => {
    if (initial) return;
    let alive = true;
    void drafts.list().then((next) => {
      if (!alive) return;
      setEntries(next);
      setSelected(next[0]?.draftId ?? "");
    }).catch((error) => { if (alive) action.report(error); });
    return () => { alive = false; };
  }, [drafts, initial, action.report]);
  // The initial-focus selector can only fall back to Cancel while the draft
  // list is still loading (Preview is disabled without a version). Once the
  // selected version arrives, move focus to Preview if it is still resting
  // on that fallback, without stealing focus the user has since moved.
  useEffect(() => {
    if (!version) return;
    const preview = () => document.querySelector<HTMLElement>('[data-testid="document-draft-preview"]');
    const active = document.activeElement;
    if (active === document.body || active instanceof HTMLIFrameElement
      || (active instanceof HTMLElement && active.dataset.testid === "document-recovery-cancel")) {
      preview()?.focus();
    }
    // The workbook editor behind this modal can grab focus while its frame
    // finishes loading; keep the dialog's intended control focused instead.
    const reclaim = window.setInterval(() => {
      const active = document.activeElement;
      if (active instanceof HTMLIFrameElement || active === document.body) preview()?.focus();
    }, 100);
    const stop = window.setTimeout(() => window.clearInterval(reclaim), 3000);
    return () => {
      window.clearInterval(reclaim);
      window.clearTimeout(stop);
    };
  }, [version]);

  return <Modal title={label("恢复草稿", "Recover draft")} testId="document-draft-recovery"
    initialFocus='[data-testid="document-draft-preview"]:not(:disabled), [data-testid="document-recovery-cancel"]'
    returnFocus={returnFocus} onCancel={() => { if (!action.busy) onClose(); }} footer={<>
      <Button data-testid="document-draft-preview" disabled={!version || !!action.busy} busy={action.busy === "preview"}
        onClick={() => version && void action.run("preview", async () => { await openReadOnly(await drafts.read(version)); onClose(); })}>
        {label("只读查看", "View read-only")}
      </Button>
      <Button data-testid="document-draft-copy" disabled={!version || !!action.busy} busy={action.busy === "copy"}
        onClick={() => version && void action.run("copy", async () => {
          const copy = await drafts.read(version);
          const saved = await saveCopy(new Uint8Array(await copy.arrayBuffer()));
          if (saved) setFeedback(label(`已另存 ${saved}`, `Saved copy ${saved}`));
        })}>{label("另存副本…", "Save a copy…")}</Button>
      <Button variant="danger" data-testid="document-draft-discard"
        disabled={!version || !!action.busy} onClick={() => {
          if (!discard) { setDiscard(true); return; }
          if (version) void action.run("discard", async () => {
            if (!(await drafts.discard(version.draftId, version.revision))) {
              throw new Error(label("草稿已变化。", "The draft changed."));
            }
            const next = await drafts.list();
            setEntries(next);
            setSelected(next[0]?.draftId ?? "");
            setDiscard(false);
          });
        }}>{discard ? label("确认丢弃", "Confirm discard") : label("丢弃", "Discard")}</Button>
      <Button data-testid="document-recovery-cancel" disabled={!!action.busy} onClick={onClose}>
        {label("取消", "Cancel")}
      </Button>
      <Button variant="primary" data-testid="document-draft-resume"
        disabled={!version || !current || !!action.busy} busy={action.busy === "resume"} aria-describedby={`${id}-status`}
        onClick={() => version && void action.run("resume", async () => {
          await preserveEdits();
          const document = await drafts.read(version, true);
          resume(document, version);
        })}>{label("恢复", "Recover")}</Button>
    </>}>
    <p>{name}</p>
    <fieldset disabled={!!action.busy}>
      <legend>{label("草稿版本", "Draft versions")}</legend>
      {entries?.map(({ draftId, version, error }) => <label className="block" key={draftId}>
        <input type="radio" name={id} value={draftId} className="mr-2" checked={selected === draftId}
          onChange={() => { setSelected(draftId); setDiscard(false); setFeedback(""); }} />
        {version ? versionLabel(version.updatedAt, version.checksum) + " · "
          + label(`修订 ${version.revision} · ${version.operations} 项修改 · ${version.bytes} 字节`,
            `Revision ${version.revision} · ${version.operations} edits · ${version.bytes} bytes`) : error}
      </label>)}
    </fieldset>
    {version && <p>{label("草稿基线", "Draft baseline")} · {versionLabel(version.baseModifiedAt, version.baseDigest)}</p>}
    <p id={`${id}-status`} role="status">{version && !current
      ? label(`磁盘版本已变化 · ${lease.baseline.digest.slice(0, 8)}`, `The disk version changed · ${lease.baseline.digest.slice(0, 8)}`)
      : discard ? label("确认丢弃当前选择的草稿。", "Confirm deletion of the selected draft.")
        : entries?.length ? "" : entries ? label("没有可恢复的草稿。", "There are no recoverable drafts.")
          : label("正在读取草稿…", "Reading drafts…")}</p>
    {feedback && <p role="status">{feedback}</p>}
    {action.error && <DraftRecoveryError key={action.error} error={action.error} draftId={selected} />}
  </Modal>;
}

function DraftRecoveryError({ error, draftId }: { error: string; draftId: string }) {
  const label = useViewerLabels();
  const [copyStatus, setCopyStatus] = useState("");
  const locked = error.includes("VAULT_LOCKED");
  const details = draftId ? `${error}\n${label("草稿 ID", "Draft ID")} ${draftId}` : error;
  return <div>
    <p role="alert" data-testid="document-draft-error">{locked
      ? label("保险库已锁定。请在设置中解锁保险库，然后重试恢复草稿。",
        "Vault is locked. Unlock Vault in Settings, then retry opening the draft.")
      : label("无法读取所选草稿。请重试或复制详情。", "Could not open the selected draft. Retry or copy the details.")}</p>
    <details><summary>{label("错误详情", "Error details")}</summary><p>{details}</p></details>
    <Button data-testid="document-draft-copy-error" onClick={() => {
      void writeText(details).then(() => setCopyStatus(label("已复制详情。", "Details copied.")),
        () => setCopyStatus(label("无法复制详情。请展开并手动复制。", "Could not copy details. Expand and copy them manually.")));
    }}>{label("复制详情", "Copy details")}</Button>
    {copyStatus && <p role="status" data-testid="document-draft-error-copy-status">{copyStatus}</p>}
  </div>;
}

function versionLabel(seconds: number, digest: string) {
  return new Date(seconds * 1000).toLocaleString() + " · " + digest.slice(0, 8);
}

function useRecoveryAction() {
  const lock = useRef(false);
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");
  const report = useRef((reason: unknown) => setError(editDocumentError(reason))).current;
  return { busy, error, report, async run(name: string, run: () => Promise<void>) {
    if (lock.current) return;
    lock.current = true;
    setBusy(name);
    setError("");
    try { await run(); }
    catch (failure) { report(failure); }
    finally { lock.current = false; setBusy(""); }
  } };
}
