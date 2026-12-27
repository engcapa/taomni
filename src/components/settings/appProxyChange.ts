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
  const hasImpact = Boolean(requirement && (
    (requirement.items?.length ?? 0) > 0
    || (requirement.rebuildViews?.length ?? 0) > 0
    || requirement.state === "unknown"
  ));
  if (requirement && hasImpact) {
    const confirmed = await adapter.review(requirement);
    if (!isCurrent()) return { kind: "superseded-after-review" };
    if (!confirmed) return { kind: "cancelled" };
    const checked = await adapter.preflight(next, current);
    if (!isCurrent()) return { kind: "superseded-after-review" };
    if (
      (checked?.token ?? null) !== (requirement.token ?? null)
      || (checked?.rebuildViews ?? []).join(",") !== (requirement.rebuildViews ?? []).join(",")
    ) {
      throw new Error("proxy-preflight-stale");
    }
  }
  return { kind: "approved", token: requirement?.token || undefined };
}
