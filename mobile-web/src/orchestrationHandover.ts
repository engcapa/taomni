import type { MobileOrchSnapshot } from "./OrchestrationPanel";

export type Run = MobileOrchSnapshot["snapshot"]["runs"][number];
type Transfer = NonNullable<Run["mobileHandover"]>;
export type Action = "handover" | "handover_withdraw" | "handover_accept" | "handover_reject";

export const unconfirmed = "原交接结果尚未核实，请联网刷新并核对原运行。不会自动重发。";

export function canWithdraw(transfer: Run["mobileHandover"]) {
  // The host evaluates expiry in its own clock domain, including on every write.
  return transfer?.state === "pending" && transfer.direction === "desktop"
    && typeof transfer.id === "string" && !!transfer.id.trim()
    && typeof transfer.targetDir === "string" && !!transfer.targetDir.trim()
    && typeof transfer.expires === "number" && Number.isSafeInteger(transfer.expires) && transfer.expires > 0;
}

export function handoverLabel(transfer: Transfer) {
  switch (transfer.state) {
    case "pending": return transfer.direction === "mobile" ? "桌面请求手机接续" : "等待桌面确认";
    case "accepted": return transfer.direction === "mobile" ? "手机已接收" : "桌面已接收";
    case "rejected": return transfer.direction === "mobile" ? "手机已拒绝" : "桌面已拒绝";
    case "expired": return "交接已过期";
    case "revoked": return "交接已撤回或授权已撤销";
    default: return "未知交接状态";
  }
}

// Keep the original snapshot identity only in this mounted panel. A refresh
// can check a result, never enqueue the request or supply a missing offer ID.
export interface Review {
  action: Action;
  runId: string;
  generation: string;
  authority?: string;
  targetDir: string;
  id?: string;
  expires?: number;
  acknowledged?: boolean;
}

export function recordReceipt(review: Review, receipt: Record<string, unknown>) {
  if (receipt.runId !== review.runId) return;
  if (review.action === "handover") {
    if (receipt.action !== "handover" || receipt.target !== "desktop" || receipt.targetDir !== review.targetDir
      || typeof receipt.id !== "string" || !receipt.id.trim()) return;
    review.id = receipt.id;
  } else {
    const withdraw = review.action === "handover_withdraw";
    const state = withdraw ? "revoked" : review.action === "handover_accept" ? "accepted" : "rejected";
    if (receipt.id !== review.id || receipt.direction !== (withdraw ? "desktop" : "mobile") || receipt.state !== state) return;
  }
  review.acknowledged = true;
}

// The workspace route echoes the client's validated spelling; the stored
// snapshot uses the canonical Windows verbatim prefix on DOS and UNC paths.
function sameTarget(original: string, canonical: string) {
  if (original === canonical) return true;
  if (/^[a-z]:\\/i.test(original)) return canonical === "\\\\?\\" + original;
  return original.startsWith("\\\\") && canonical === "\\\\?\\UNC\\" + original.slice(2);
}

export function reviewResult(review: Review, data: MobileOrchSnapshot) {
  if (data.deviceCapabilities?.observe !== true || data.deviceCapabilities.operate !== true) return "";
  const runs = data.snapshot.runs.filter(run => run.id === review.runId);
  const transfer = runs.length === 1 ? runs[0].mobileHandover : null;
  const outgoing = review.action === "handover" || review.action === "handover_withdraw";
  if (review.authority !== data.deviceAuthorityRevision || review.generation !== data.snapshot.generation ||
      !review.id || transfer?.id !== review.id || transfer.direction !== (outgoing ? "desktop" : "mobile") ||
      !sameTarget(review.targetDir, transfer.targetDir) ||
      (review.expires !== undefined && transfer.expires !== review.expires)) return unconfirmed;

  if (transfer.state === "pending") {
    if (review.action === "handover" && review.acknowledged) return `已请求接续至桌面端（${review.targetDir}）`;
    return "原交接仍待确认，请刷新核对后再决定是否重试。";
  }
  if (transfer.state === "revoked" && review.action === "handover_withdraw" && review.acknowledged) {
    return "已撤回发给桌面的交接请求。";
  }
  if (!["accepted", "rejected", "expired", "revoked"].includes(transfer.state)) return unconfirmed;
  return `已核对原交接，${handoverLabel(transfer)}。`;
}
