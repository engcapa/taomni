import type { Protected } from "../../lib/orchestration/retainedCheckout";

export const reasonKeys = {
  noOrigin: "orchestration.retainedReasonNoOrigin",
  detached: "orchestration.retainedReasonDetached",
  otherReceipt: "orchestration.retainedReasonOtherReceipt",
  notQuarantined: "orchestration.retainedReasonNotQuarantined",
  dependency: "orchestration.retainedReasonDependency",
  unverified: "orchestration.retainedReasonUnverified",
  offline: "orchestration.retainedReasonOffline",
  missing: "orchestration.retainedReasonMissing",
  baselineMissing: "orchestration.retainedReasonBaselineMissing",
  partial: "orchestration.retainedReasonPartial",
  identity: "orchestration.retainedReasonIdentity",
  busy: "orchestration.retainedReasonBusy",
  linkage: "orchestration.retainedReasonLinkage",
  unsupported: "orchestration.retainedReasonUnsupported",
  conflict: "orchestration.retainedReasonConflict",
  unsafeEntry: "orchestration.retainedReasonUnsafeEntry",
  limit: "orchestration.retainedReasonLimit",
} as const satisfies Record<Protected["reason"], string>;
