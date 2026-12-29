import type { AppProxyConfig } from "../../lib/ipc/proxy";

/** A removable consumer reports anonymous/nonsecret impact for a candidate. */
export interface AppProxyImpact {
  token: string;
  state: string;
  items: { tabId: string; source: string }[];
  platformLeaveSupported: boolean;
  rebuildViews: string[];
}

export interface AppProxyReview {
  preflight(next: AppProxyConfig, current: AppProxyConfig): Promise<AppProxyImpact | null>;
  review(impact: AppProxyImpact): Promise<boolean>;
}

export type PreparedAppProxyChange =
  | { kind: "approved"; token?: string }
  | { kind: "cancelled" }
  | { kind: "superseded-before-review" }
  | { kind: "superseded-after-review" };

function identified(value: unknown): value is string {
  return typeof value === "string" && value.trim().length > 0;
}

export function isApplicationEditor(view?: AppProxyConfig): boolean {
  return view?.projectionVersion === 1 && view.area === "application" && identified(view.editId);
}

function validReview(impact: AppProxyImpact) {
  return identified(impact.token) && ["allowed", "clear", "needs-confirm", "unknown"].includes(impact.state)
    && typeof impact.platformLeaveSupported === "boolean"
    && Array.isArray(impact.rebuildViews) && impact.rebuildViews.every(identified)
    && Array.isArray(impact.items) && impact.items.every(item =>
      identified(item?.tabId) && typeof item.source === "string");
}

function sameReview(accepted: AppProxyImpact, current: AppProxyImpact | null): boolean {
  return !!current && validReview(current) && accepted.token === current.token && accepted.state === current.state
    && accepted.platformLeaveSupported === current.platformLeaveSupported
    && accepted.rebuildViews.length === current.rebuildViews?.length
    && accepted.rebuildViews.every((id, index) => id === current.rebuildViews[index])
    && accepted.items.length === current.items?.length
    && accepted.items.every(({ tabId, source }, index) =>
      tabId === current.items[index]?.tabId && source === current.items[index]?.source);
}

/** No persistence or renderer dependencies: the original owner and exact
 * review must survive both asynchronous boundaries before the caller writes.
 * A superseding field during initial preflight may be coalesced; one arriving
 * during an explicit review must not inherit the previous decision. Native
 * still validates and consumes the token as part of the actual write. */
export async function prepareAppProxyChange(
  adapter: AppProxyReview,
  next: AppProxyConfig,
  current: AppProxyConfig,
  isCurrent: () => boolean,
): Promise<PreparedAppProxyChange> {
  const requirement = await adapter.preflight(next, current);
  if (!isCurrent()) return { kind: "superseded-before-review" };
  if (requirement && !validReview(requirement)) {
    throw new Error("proxy-preflight-stale");
  }
  const hasImpact = Boolean(requirement && (
    (requirement.items?.length ?? 0) > 0
    || (requirement.rebuildViews?.length ?? 0) > 0
    || requirement.state === "unknown" || requirement.state === "needs-confirm"
  ));
  if (requirement && hasImpact) {
    const confirmed = await adapter.review(requirement);
    if (!isCurrent()) return { kind: "superseded-after-review" };
    if (!confirmed) return { kind: "cancelled" };
    const checked = await adapter.preflight(next, current);
    if (!isCurrent()) return { kind: "superseded-after-review" };
    if (!sameReview(requirement, checked)) {
      throw new Error("proxy-preflight-stale");
    }
  }
  return { kind: "approved", token: requirement?.token || undefined };
}
