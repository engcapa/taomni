import type { ModuleNetworkConfig } from "../lib/ipc/plugin";
import type { RateSnapshot } from "../../src-tauri/plugins/calculator/renderer/rates";
import type { RateProgress } from "../../src-tauri/plugins/calculator/renderer/useRateUpdates";

const prefix = "taomni.preview.calculator.";
const networkDefaults: ModuleNetworkConfig = {
  mode: "app",
  custom: {
    enabled: true, mode: "manual", session_id: "", kind: "http",
    host: "", port: 3128, username: "", password_ref: "",
  },
};

interface PreviewTransfer {
  started: number;
  revision: number;
  stopped?: number;
  snapshot: RateSnapshot | null;
}

function read<T>(name: string): T | null {
  try { return JSON.parse(localStorage.getItem(prefix + name + ".v1") ?? "null") as T | null; }
  catch { return null; }
}

function save(name: string, data: unknown) {
  localStorage.setItem(prefix + name + ".v1", JSON.stringify(data));
}

function status(task: PreviewTransfer | null): RateProgress | null {
  if (!task) return null;
  const total = 1600;
  const elapsed = (task.stopped ?? Date.now()) - task.started;
  const downloaded = Math.min(total, Math.floor(Math.max(0, elapsed) / 4));
  const revision = task.revision;
  if (task.stopped) return { phase: "cancelled", downloaded, total, revision };
  if (elapsed < 6500) return { phase: "downloading", downloaded, total, revision };
  if (!task.snapshot) return { phase: "failed", downloaded: 0, total: null, revision, error: "Reference rate source unavailable in preview" };
  save("rates", task.snapshot);
  return { phase: "completed", downloaded: total, total, revision };
}

export function invokeCalculatorPreview(command: string, payload: unknown) {
  switch (command) {
    case "calculator/preferences/read": return read("preferences");
    case "calculator/preferences/write": save("preferences", payload); return null;
    case "calculator/rates/read": return read("rates");
    case "calculator/rates/network/read": return read("network") ?? networkDefaults;
    case "calculator/rates/network/write": save("network", payload); return null;
    case "calculator/rates/status": return status(read("transfer"));
    case "calculator/rates/start": {
      const previous = status(read("transfer"));
      if (previous?.phase === "downloading") return previous;
      const settings = read<ModuleNetworkConfig>("network") ?? networkDefaults;
      const snapshot = settings.mode === "custom" && !settings.custom.host ? null : read<RateSnapshot>("rate-fixture");
      const task: PreviewTransfer = { started: Date.now(), revision: (previous?.revision ?? 0) + 1, snapshot };
      save("transfer", task);
      return status(task);
    }
    case "calculator/rates/cancel": {
      const task = read<PreviewTransfer>("transfer");
      if (!task || status(task)?.phase !== "downloading") return status(task);
      task.stopped = Date.now();
      save("transfer", task);
      return status(task);
    }
    default: throw new Error("Unknown calculator preview operation");
  }
}
