import { invoke } from "@tauri-apps/api/core";
import { invokePlugin } from "./ipc/plugin";

// No URL or filesystem path is part of this API. The active signed native
// host owns transfers. Unmounting a panel only cancels its observer.
type Owner = { identityId: string; hostInstance: string };
type Task = {
  id: string; revision: number;
  phase: "connecting" | "receiving" | "verifying" | "paused" | "ready" | "published" | "failed";
  name: string; received: number; total?: number; resumable: boolean; restartRequired: boolean;
  pending?: boolean; waitingForPage?: boolean;
};
type Snapshot = Owner & { sequence: number; tasks: Task[] };
type Request = Owner & { id: string; revision: number };
type Action = "pause" | "resume" | "cancel" | "save" | "restart";
type State = { hostInstance: string; networkStatus?: { identities: Record<string, { transfers?: Task[] }> } };

export function browserDownloads(lifetime: AbortSignal, current: () => boolean, locale: () => string) {
  const live = () => current() && !lifetime.aborted;
  return {
    watch(owner: Owner, update: (value: Snapshot) => void, unavailable: () => void) {
      let timer: number | undefined;
      let sequence = 0;
      let active = true;
      const stop = () => {
        active = false;
        window.clearTimeout(timer);
        lifetime.removeEventListener("abort", stop);
      };
      const sample = async () => {
        if (!active || !live()) return;
        try {
          const state = await invokePlugin<State>("tao-browser", "browser/state", {});
          if (!active || !live()) return;
          const tasks = state.networkStatus?.identities[owner.identityId]?.transfers;
          if (!Array.isArray(tasks) || state.hostInstance !== owner.hostInstance) throw Error("download-stale");
          update({ ...owner, sequence: ++sequence, tasks });
          if (active) timer = window.setTimeout(sample, 650);
        } catch {
          if (active && live()) unavailable();
          stop();
        }
      };
      lifetime.addEventListener("abort", stop, { once: true });
      void sample();
      return stop;
    },
    async control(target: Request, operation: Action) {
      if (!live()) throw Error("download-stale");
      const requestId = crypto.randomUUID();
      const cancel = () => {
        void invoke("core_browser_page", { request: { intent: "cancel", requestId } }).catch(() => {});
      };
      lifetime.addEventListener("abort", cancel, { once: true });
      const { hostInstance, identityId, id, revision } = target;
      try {
        const result = await invoke<{ acknowledged?: boolean; cancelled?: boolean }>("core_browser_page", {
          request: { intent: "download", operation, hostInstance, identityId, id, revision, requestId,
            language: locale().startsWith("zh") ? "zh" : "en" },
        });
        if (!live() || !(result?.acknowledged || operation === "save" && result?.cancelled)) throw Error("download-stale");
      } finally {
        lifetime.removeEventListener("abort", cancel);
      }
    },
  };
}
