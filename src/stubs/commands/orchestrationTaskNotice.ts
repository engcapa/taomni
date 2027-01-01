// Renderer examples only. Never call a native or Web notification API.
import type { OrchestrationSubscriptionSnapshot } from "../../lib/orchestration/ipc";
import type { NoticeLanguage, NoticeOwner, NoticeRecord, NoticeReview } from "../../lib/orchestration/taskNotice";
import { loadStubVault } from "./vault";

type Root = { generation: string };
type Sample = {
  subscription: string;
  records: Map<string, NoticeRecord>;
  release?: () => void;
  inconsistentRead?: boolean;
  pending?: { key: string; preview: NoticeReview };
  targets: NoticeOwner["target"][];
};
const fixtures = new WeakMap<Root, Sample>();

export function subscribeTaskNotice(state: Root, snapshot: OrchestrationSubscriptionSnapshot) {
  const targets: Sample["targets"] = [];
  for (const task of snapshot.tasks) {
    if (task.id !== "T-141" && task.id !== "T-142") continue;
    const status = task.id === "T-141" ? "completed" : "failed";
    task.state = status;
    task.uiKind = "done";
    task.planOnly = false;
    task.slotHeld = false;
    task.activeDispatchId = null;
    task.dispatchState = null;
    task.revision = "4";
    targets.push({ runId: task.runId, taskId: task.id, state: status, attempt: task.attemptCount,
      revision: task.revision, updatedAtMs: task.updatedAtMs });
  }
  fixtures.get(state)?.release?.();
  fixtures.set(state, { subscription: snapshot.subscriptionId, targets, records: fixtures.get(state)?.records ?? new Map() });
  snapshot.capabilities = ["notification.taskStatus"];
  snapshot.windowLabel = "main";
  snapshot.approvals = [];
  snapshot.questions = [];
}

type Input = {
  binding: NoticeOwner;
  command: { type: string; review?: string; language?: NoticeLanguage; confirmed?: boolean };
};

export function taskNoticeFixture(args: Record<string, unknown>, root: Root) {
  const options = new URLSearchParams(location.search);
  const session = fixtures.get(root);
  const { binding, command } = args.request as Input;
  const target = binding.target;
  if (options.get("fleetFixture") !== "task-notice" || loadStubVault().state !== "unlocked"
    || !session || session.subscription !== binding.subscriptionId || root.generation !== binding.generation
    || !session.targets.some((t) => t.taskId === target.taskId && t.runId === target.runId
      && t.state === target.state && t.revision === target.revision
      && t.updatedAtMs === target.updatedAtMs && t.attempt === target.attempt)) throw new Error();
  const key = JSON.stringify(binding);
  const now = Date.now();
  const mode = options.get("outcome");
  const existing = session.records.get(target.taskId);
  if (command.type === "status") {
    session.release?.();
    const result = mode === "limited" ? { status: "rateLimited", retryAtMs: now + 60000 } : { status: "available" };
    if (existing && mode === "recheck" && !session.inconsistentRead) {
      session.inconsistentRead = true;
      return { binding, result: { status: "available" } };
    }
    return { binding, result: existing ?? result };
  }
  if (existing || mode === "limited") throw new Error();
  if (session.pending && session.pending.preview.expiresAtMs <= now) delete session.pending;
  if (command.type === "review" && !session.pending) {
    if (mode === "unavailable") return { binding, result: { status: "unavailable" } };
    const language = command.language;
    if (language !== "en" && language !== "zh-CN") throw new Error();
    const failed = target.state === "failed";
    const body = language === "en" ? (failed ? "A task failed." : "A task completed.")
      : (failed ? "一项任务失败。" : "一项任务已完成。");
    const preview: NoticeReview = {
      status: "review", review: crypto.randomUUID(), language, title: "Taomni", body, expiresAtMs: now + 30000,
    };
    if (mode === "changed") return { binding: { ...binding, context: crypto.randomUUID() }, result: preview };
    session.pending = { key, preview };
    return { binding, result: preview };
  }
  const pending = session.pending;
  if (!pending || pending.key !== key || pending.preview.review !== command.review) throw new Error();
  if (command.type === "cancel") {
    delete session.pending;
    return { binding, result: { status: "cancelled", review: command.review } };
  }
  if (command.type !== "submit" || command.confirmed !== true || command.language !== pending.preview.language) throw new Error();
  delete session.pending;
  const result: NoticeRecord = {
    status: mode === "rejected" ? "notAccepted" : mode === "unknown" ? "uncertain" : "accepted",
    attemptedAtMs: now, language: pending.preview.language, deliveryConfirmed: false,
  };
  session.records.set(target.taskId, result);
  if (mode === "pending") {
    // Hold only this reply until the next local status check. Browser QA
    // can switch tasks deterministically while the original call is busy.
    session.release?.();
    return new Promise((resolve) => {
      session.release = () => {
        delete session.release;
        resolve({ binding, result });
      };
    });
  }
  if (mode === "lost") throw new Error();
  if (mode === "forged") return { binding, result: { ...result, deliveryConfirmed: true } };
  return { binding, result };
}
