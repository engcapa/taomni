// Browser-only tasks have no paths, URLs, native picker or disk access.
import type { browserDownloads } from "../lib/browserDownloads";
import { delay, scenario } from "./browserCompatPreview";

type Service = ReturnType<typeof browserDownloads>;
type View = Parameters<Service["watch"]>[1];
type State = Parameters<View>[0];
type Task = State["tasks"][number];

function initial(): Task[] {
  const file = (phase: Task["phase"], name: string, received: number, total?: number): Task => ({
    id: crypto.randomUUID(), revision: 0, name, phase, received, total,
    resumable: phase === "receiving", restartRequired: phase === "failed",
  });
  return [
    file("receiving", "sample.bin", 4096, 8192),
    file("ready", "ready.txt", 321, 321),
    file("failed", "expired.bin", 4096),
  ];
}

export function downloadPreview(signal: AbortSignal, live: () => boolean): Service {
  const models = new Map<string, State>();
  const observers = new Map<string, Set<View>>();
  signal.addEventListener("abort", () => { models.clear(); observers.clear(); }, { once: true });
  return {
    watch(owner, notify, unavailable) {
      const key = owner.hostInstance + "/" + owner.identityId;
      if (!live() || signal.aborted) {
        unavailable();
        return () => {};
      }
      const state = models.get(key) ?? { ...owner, sequence: 1, tasks: scenario()?.transfers ? initial() : [] };
      models.set(key, state);
      const group = observers.get(key) ?? new Set<View>();
      group.add(notify);
      observers.set(key, group);
      notify(state);
      return () => { group.delete(notify); };
    },
    async control(target, operation) {
      await delay(scenario()?.saveMs);
      const key = target.hostInstance + "/" + target.identityId;
      const state = models.get(key);
      const item = state?.tasks.find((row) => row.id === target.id);
      if (!scenario()?.transfers || !live() || signal.aborted || !state || item?.revision !== target.revision) {
        throw Error("download-stale");
      }
      const phase = operation === "pause" ? "paused" : operation === "resume" ? "receiving" :
        operation === "save" ? "published" : undefined;
      state.tasks = phase ? state.tasks.map((row) => row !== item ? row :
        { ...row, revision: row.revision + 1, phase }) : state.tasks.filter((row) => row !== item);
      ++state.sequence;
      for (const update of observers.get(key) ?? []) update(state);
    },
  };
}
