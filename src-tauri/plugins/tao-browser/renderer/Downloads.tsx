import { useEffect, useState } from "react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { ConfirmDialog } from "../../../crates/taomni-plugin-api/frontend/ui/ConfirmDialog";
import type { Translate } from "./control";

type Owner = { identityId: string; hostInstance: string };
type Phase = "connecting" | "receiving" | "verifying" | "paused" | "ready" | "published" | "failed";
type Action = "pause" | "resume" | "cancel" | "save" | "restart";
type Task = {
  id: string; revision: number; phase: Phase; name: string; received: number; total?: number;
  resumable: boolean; restartRequired: boolean; pending?: boolean; waitingForPage?: boolean;
};
type Target = Owner & { id: string; revision: number };
export type DownloadService = {
  // Initial snapshot and subsequent complete snapshots come from the same
  // background owner. Closing the panel only drops the observer.
  watch: (owner: Owner, update: (value: Owner & { sequence: number; tasks: Task[] }) => void,
    unavailable: () => void) => () => void;
  control: (target: Target, action: Action) => Promise<void>;
};

function TransferRow({ task, owner, service, t }: {
  task: Task; owner: Owner; service: DownloadService; t: Translate;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);
  const [confirm, setConfirm] = useState<Target>();
  const [publish, setPublish] = useState<Target>();
  const disabled = busy || !!task.pending;
  const target = { ...owner, id: task.id, revision: task.revision };
  const names = {
    connecting: t("Connecting", "正在连接"), receiving: t("Downloading", "正在下载"),
    paused: t("Paused", "已暂停"), verifying: t("Verifying", "正在校验"),
    ready: t("Choose a location", "请选择保存位置"), published: t("Saved", "已保存"),
    failed: t("Download failed", "下载失败"),
  };
  async function submit(action: Action, original = target) {
    if (disabled) return;
    setBusy(true);
    setError(false);
    try { await service.control(original, action); }
    catch { setError(true); }
    finally { setBusy(false); }
  }
  const total = task.total;
  const known = total !== undefined && total > 0;
  const active = task.phase === "receiving" || task.phase === "connecting";
  return <li data-testid="bv2-transfer" data-phase={task.phase} aria-busy={disabled}>
    <bdi>{task.name}</bdi> · {names[task.phase]}
    <div className="tb-row">
      <span>{task.received} B{total !== undefined && <> / {total} B</>}
        {known && <> · {Math.floor(100 * task.received / total)}%</>}</span>
      {active && <progress aria-label={task.name} {...(known ? { max: total, value: task.received } : {})} />}
      {task.phase === "receiving" && task.resumable &&
        <Button data-testid="bv2-transfer-pause" disabled={disabled} onClick={() => void submit("pause")}>{t("Pause", "暂停")}</Button>}
      {(task.phase === "paused" || task.phase === "failed") && task.resumable && !task.restartRequired &&
        <Button data-testid="bv2-transfer-resume" disabled={disabled} onClick={() => void submit("resume")}>{t("Resume", "继续")}</Button>}
      {task.phase === "ready" &&
        <Button data-testid="bv2-transfer-save" disabled={disabled} onClick={() => setPublish(target)}>{t("Save as…", "另存为…")}</Button>}
      {task.phase !== "published" && task.phase !== "verifying" && !task.restartRequired &&
        <Button data-testid="bv2-transfer-cancel" disabled={disabled} onClick={() => void submit("cancel")}>{t("Cancel", "取消")}</Button>}
      {task.phase === "failed" && task.restartRequired &&
        <Button data-testid="bv2-transfer-restart" disabled={disabled} onClick={() => setConfirm(target)}>{t("Discard partial file", "丢弃分片")}</Button>}
    </div>
    {task.waitingForPage && <p role="status">{t("Reconnect a page with this identity before resuming.",
      "请先用此身份重新连接网页，再手动续传。")}</p>}
    {task.phase === "failed" && <p role="alert">{task.restartRequired ?
      t("The partial file cannot be reused. Discard it, then request the download again.", "无法安全续传。请丢弃分片后重新发起下载。") :
      task.resumable ? t("Check the connection, then resume.", "检查网络连接后继续。") :
        t("Request a new download from the original page.", "请回到原页面重新发起下载。")}</p>}
    {error && <p role="alert">{t("Action failed. Check the task and try again.", "操作失败，请检查任务后重试。")}</p>}
    {publish && <ConfirmDialog title={t("Save this web download?", "保存网页下载？")}
      message={task.name + t(" · Untrusted files can damage your computer. Choose a new file name. Existing files are preserved.",
        " · 未受信任的文件可能损害计算机。请选择新文件名，不会覆盖现有文件。")}
      danger confirmLabel={t("Choose location", "选择位置")} cancelLabel={t("Cancel", "取消")}
      onCancel={() => setPublish(undefined)}
      onConfirm={() => { setPublish(undefined); void submit("save", publish); }} />}
    {confirm && <ConfirmDialog title={t("Discard downloaded bytes?", "丢弃已下载的分片？")} message={task.name}
      danger confirmLabel={t("Discard", "丢弃")} cancelLabel={t("Cancel", "取消")}
      onCancel={() => setConfirm(undefined)}
      onConfirm={() => { setConfirm(undefined); void submit("restart", confirm); }} />}
  </li>;
}

export function Downloads({ identityId, hostInstance, service, showCompleted, t }: Owner & {
  service: DownloadService; showCompleted: boolean; t: Translate;
}) {
  const [tasks, setTasks] = useState<Task[]>();
  const [failed, setFailed] = useState(false);
  const [attempt, retry] = useState(0);
  useEffect(() => {
    let active = true;
    let sequence = -1;
    setFailed(false);
    setTasks(undefined);
    const fail = () => {
      if (!active) return;
      active = false;
      setFailed(true);
    };
    const stop = service.watch({ identityId, hostInstance }, (snapshot) => {
      if (!active || snapshot.hostInstance !== hostInstance || snapshot.identityId !== identityId) return;
      if (!Number.isSafeInteger(snapshot.sequence) || snapshot.sequence <= sequence ||
          snapshot.tasks.length > 512 || new Set(snapshot.tasks.map((item) => item.id)).size !== snapshot.tasks.length ||
          snapshot.tasks.some((task) => !Number.isSafeInteger(task.received) || task.received < 0 ||
            (task.total !== undefined && (!Number.isSafeInteger(task.total) || task.total < task.received)))) {
        fail();
        return;
      }
      sequence = snapshot.sequence;
      setTasks(snapshot.tasks);
    }, fail);
    return () => { active = false; stop(); };
  }, [identityId, hostInstance, service, attempt]);
  if (failed) return <p role="alert">{t("Download status unavailable.", "无法读取下载状态。")}
    <Button onClick={() => retry((n) => n + 1)}>{t("Retry", "重试")}</Button></p>;
  if (!tasks) return <p role="status">{t("Reading tasks…", "正在读取任务…")}</p>;
  const entries = tasks.filter((item) => showCompleted || item.phase !== "published");
  return entries.length ? <ul data-testid="bv2-transfers">{entries.map((task) =>
    <TransferRow key={task.id} task={task} owner={{ identityId, hostInstance }} service={service} t={t} />
  )}</ul> : <p>{t("No downloads to show.", "暂无可显示的下载任务。")}</p>;
}
