import { useEffect, useState } from "react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { ConfirmDialog } from "../../../crates/taomni-plugin-api/frontend/ui/ConfirmDialog";
import type { Translate } from "./control";

type Owner = { identityId: string; hostInstance: string };
type Phase = "connecting" | "receiving" | "verifying" | "paused" | "ready" | "published" | "failed";
type Action = "pause" | "resume" | "cancel" | "save" | "restart";
type Task = {
  id: string; revision: number; phase: Phase; name: string; received: number; total?: number;
  resumable: boolean; restartRequired: boolean;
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
  const target = { ...owner, id: task.id, revision: task.revision };
  const names = {
    connecting: t("Connecting", "正在连接"), receiving: t("Downloading", "正在下载"),
    paused: t("Paused", "已暂停"), verifying: t("Verifying", "正在校验"),
    ready: t("Choose a location", "请选择保存位置"), published: t("Saved", "已保存"),
    failed: t("Download failed", "下载失败"),
  };
  async function submit(action: Action, original = target) {
    if (busy) return;
    setBusy(true);
    setError(false);
    try { await service.control(original, action); }
    catch { setError(true); }
    finally { setBusy(false); }
  }
  const total = task.total;
  const known = total !== undefined && total > 0;
  const active = task.phase === "receiving" || task.phase === "connecting";
  return <li>
    <bdi>{task.name}</bdi> · {names[task.phase]}
    <div className="tb-row">
      <span>{task.received} B{total !== undefined && <> / {total} B</>}
        {known && <> · {Math.floor(100 * task.received / total)}%</>}</span>
      {active && <progress aria-label={task.name} {...(known ? { max: total, value: task.received } : {})} />}
      {task.phase === "receiving" && task.resumable &&
        <Button disabled={busy} onClick={() => void submit("pause")}>{t("Pause", "暂停")}</Button>}
      {(task.phase === "paused" || task.phase === "failed") && task.resumable && !task.restartRequired &&
        <Button disabled={busy} onClick={() => void submit("resume")}>{t("Resume", "继续")}</Button>}
      {task.phase === "ready" &&
        <Button disabled={busy} onClick={() => void submit("save")}>{t("Save as…", "另存为…")}</Button>}
      {task.phase !== "published" && task.phase !== "verifying" &&
        <Button disabled={busy} onClick={() => void submit("cancel")}>{t("Cancel", "取消")}</Button>}
      {task.phase === "failed" && task.restartRequired &&
        <Button disabled={busy} onClick={() => setConfirm(target)}>{t("Restart download", "重新下载")}</Button>}
    </div>
    {task.phase === "failed" && <p role="alert">{task.restartRequired ?
      t("The previous bytes cannot be reused. Restart to replace them.", "原分片无法安全续传。重新下载会替换原分片。") :
      task.resumable ? t("Check the connection, then resume.", "检查网络连接后继续。") :
        t("Request a new download from the original page.", "请回到原页面重新发起下载。")}</p>}
    {error && <p role="alert">{t("Action failed. Check the task and try again.", "操作失败，请检查任务后重试。")}</p>}
    {confirm && <ConfirmDialog title={t("Discard downloaded bytes?", "丢弃已下载的分片？")} message={task.name}
      danger confirmLabel={t("Restart", "重新下载")} cancelLabel={t("Cancel", "取消")}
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
  return entries.length ? <ul>{entries.map((task) =>
    <TransferRow key={task.id} task={task} owner={{ identityId, hostInstance }} service={service} t={t} />
  )}</ul> : <p>{t("No downloads to show.", "暂无可显示的下载任务。")}</p>;
}
