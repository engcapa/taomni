import type { Dataset, Space, StorageHealth, StorageStatus } from "./storage";
import type { TranslateFn } from "./i18n";
import { providerOf, registry } from "./storageProviders";

type Source = Dataset | Space;
export const projects = (status: StorageStatus): Source[] => [...(status.datasets ?? []), ...status.spaces];

export function projectName(t: TranslateFn, status: StorageStatus, source: Source) {
  const c = status.connections.find((item) => item.id === source.connection);
  const provider = c && registry(status).find((p) => p.id === providerOf(c));
  const type = provider ? t(provider.labelKey) : t("centralStorage.PROVIDER_UNAVAILABLE");
  return [type, c?.account || c?.label, source.connection.slice(0, 8),
    t("centralStorage." + ("kind" in source ? source.kind : "space")), source.id.slice(0, 8)].filter(Boolean).join(" · ");
}

const priority = [
  "statusAuth", "statusConflict", "statusOffline", "statusLocked", "statusAttention",
  "statusReview", "statusWaiting", "statusBusy", "statusInitial", "statusManual", "statusReady", "statusUnbound",
];

export function issue(label: string) {
  return priority.indexOf(label) <= priority.indexOf("statusWaiting");
}

export function projectHealth(source: Source, health?: StorageHealth, offline = false) {
  const errors = [health?.error, ...Object.values(health?.linkErrors ?? {})].filter(Boolean);
  const has = (...codes: string[]) => errors.some((v) => v && codes.includes(v));
  if (!source.available || has("AUTH_REQUIRED", "IDENTITY_CHANGED")) return "statusAuth";
  if (health?.conflicts || has("CONFLICT", "TAG_CONFLICT", "LINK_DIVERGED", "MULTIPLE_HEADS", "STALE_BASE")) return "statusConflict";
  if (offline || has("NETWORK", "TIMEOUT", "PROXY")) return "statusOffline";
  if (has("VAULT_LOCKED", "KEY_REQUIRED")) return "statusLocked";
  if (errors.some((e) => e !== "SYNC_PENDING")) return "statusAttention";
  if ("kind" in source && source.confirmed === false && !source.recovering) return "statusReview";
  if (health?.pending || ("kind" in source && source.recovering) || has("SYNC_PENDING")) return "statusWaiting";
  if (!health?.checkedAt) return "statusInitial";
  return source.automatic ? "statusReady" : "statusManual";
}

export function summarize(status: StorageStatus, offline: boolean, connection?: string) {
  let label = "statusUnbound";
  let pending = 0;
  for (const source of projects(status)) {
    if (connection !== undefined && source.connection !== connection) continue;
    const health = status.health?.[source.id];
    pending += Math.max(health?.pending ?? 0, "kind" in source && source.recovering ? 1 : 0);
    const current = projectHealth(source, health, offline);
    if (priority.indexOf(current) < priority.indexOf(label)) label = current;
  }
  // Leave transient activity out of the stable result. Detail surfaces own
  // instant progress and the indicator applies its independent 3 s delay.
  return { label, pending };
}

export function taskBytes(active: NonNullable<StorageStatus["active"]>) {
  const { done, total } = active;
  const bytes = done.toLocaleString() + " B";
  if (total == null) return bytes;
  const percent = total === 0 ? 100 : Math.min(100, Math.floor(100 * done / total));
  return bytes + " / " + total.toLocaleString() + " B · " + percent + "%";
}
