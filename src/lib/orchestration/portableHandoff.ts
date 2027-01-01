import type { OrchestrationResponse, OrchestrationTask } from "./ipc";
import {
  handoffRecipientIdentity, handoffRoute, handoffTarget,
  type HandoffPreview, type HandoffPurpose, type HandoffSelection,
} from "./taskHandoff";

export type PortableOptions = {
  budgetTokens: number;
  includeSummary: boolean;
  includeRecent: boolean;
};

export type PortableSelection = HandoffSelection & { purpose: "review"; portable: PortableOptions };
export type PortableItem = {
  itemId: string;
  kind: "task" | "decision" | "summary" | "message";
  content: string;
  label: "internal";
  priority: 1 | 2 | 3 | 4;
};
type Omission = { itemId: string; reason: "budget_exceeded"; originalBytes: number };
export type PortablePreview = Omit<HandoffPreview,
  "sourceRead" | "selection" | "selectedItems" | "omittedRanges" | "budgetBytes"> & {
    sourceRead?: never;
    selection: PortableSelection;
    selectedItems: PortableItem[];
    omittedRanges: Omission[];
    budgetBytes: number;
    earlier: number;
  };
export type TransferPreview = HandoffPreview | PortablePreview;

function exact(value: unknown, keys: string[]): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value) &&
    Object.keys(value).length === keys.length && keys.every((key) => Object.hasOwn(value, key));
}

function validOptions(value: unknown): value is PortableOptions {
  return exact(value, ["budgetTokens", "includeSummary", "includeRecent"]) &&
    typeof value.budgetTokens === "number" && Number.isInteger(value.budgetTokens) &&
    value.budgetTokens >= 1000 && value.budgetTokens <= 64000 &&
    typeof value.includeSummary === "boolean" && typeof value.includeRecent === "boolean";
}

function scoped({ requestedScope: scope }: OrchestrationTask) {
  return Array.isArray(scope) && scope[0] === "worktree:read" &&
    (scope.length === 1 || scope.length === 2 && scope[1] === "worktree:write");
}

// The snapshot can qualify a candidate. Only Core checks the original phase,
// approved plan and artifact. A title or branch cannot establish those facts.
export function portablePair(source: OrchestrationTask, target: OrchestrationTask) {
  return handoffRecipientIdentity(source, target) && source.state === "completed" &&
    !source.parentTaskId && !source.planOnly && !source.operationId && source.activeDispatchId == null && !source.slotHeld &&
    Array.isArray(source.dependsOn) && source.dependsOn.length === 1 && typeof source.dependsOn[0] === "string" &&
    !!source.dependsOn[0] && source.dependsOn[0] !== source.id && source.dependsOn[0] !== target.id &&
    (source.agentId === "Claude Code" || source.agentId === "ACP · Gemini") &&
    target.agentId === "Codex" && scoped(source) && scoped(target) &&
    source.requestedScope?.length === target.requestedScope?.length &&
    Array.isArray(target.dependsOn) && target.dependsOn.length === 1 && target.dependsOn[0] === source.id;
}

export function portableCandidate(source: OrchestrationTask, target: OrchestrationTask) {
  return portablePair(source, target) && handoffTarget(source, target) && target.state === "running" &&
    typeof target.activeDispatchId === "string" && !!target.activeDispatchId.trim() &&
    target.activeDispatchId !== "new" && target.activeDispatchId !== source.activeDispatchId;
}

export function portableSelection(source: OrchestrationTask, target: OrchestrationTask,
  purpose: HandoffPurpose, fields: unknown, portable: unknown): PortableSelection | null {
  if (purpose !== "review" || !Array.isArray(fields) || fields.length ||
    !validOptions(portable) || !portableCandidate(source, target)) return null;
  const route = handoffRoute(source, target, purpose);
  return route && { ...route, purpose, fields: [], portable: { ...portable } };
}

function sameSelection(value: unknown, expected: PortableSelection) {
  if (!exact(value, Object.keys(expected)) || !Array.isArray(value.fields) || value.fields.length ||
    !validOptions(value.portable)) return false;
  const choice = value.portable;
  return Object.entries(expected).every(([key, item]) =>
    key === "fields" || key === "portable" || value[key] === item) &&
    choice.budgetTokens === expected.portable.budgetTokens &&
    choice.includeSummary === expected.portable.includeSummary && choice.includeRecent === expected.portable.includeRecent;
}

function field(value: unknown, id: string, kind: PortableItem["kind"], priority: number): value is PortableItem {
  return exact(value, ["itemId", "kind", "label", "content", "priority"]) && value.itemId === id &&
    value.kind === kind && value.label === "internal" && value.priority === priority && typeof value.content === "string";
}

export function portableBytes(preview: Pick<PortablePreview,
  "handoffId" | "sourceTaskId" | "selectedItems" | "selection" | "earlier" | "omittedRanges">) {
  return new TextEncoder().encode(JSON.stringify({
    handoffId: preview.handoffId,
    sourceTaskId: preview.sourceTaskId,
    deliveryMode: "native",
    deliveryState: "pending",
    purpose: "review",
    untrustedData: true,
    items: preview.selectedItems,
    portable: {
      budgetTokens: preview.selection.portable.budgetTokens,
      earlier: preview.earlier,
      omittedCount: preview.omittedRanges.length,
    },
  })).length;
}

function validItems(preview: PortablePreview, source: OrchestrationTask) {
  const { selectedItems: items, omittedRanges: omitted, earlier, selection } = preview;
  const { includeSummary, includeRecent } = selection.portable;
  const base = includeSummary ? 3 : 2;
  const recent = items.length - base;
  const total = recent + omitted.length;
  const decision = source.requestedScope?.includes("worktree:write") ? "planChangeApproved" : "planReadApproved";
  if (recent < 0 || total > 32 || (!includeRecent && total) ||
    !Number.isInteger(earlier) || earlier < 0 || earlier > 0xffff_ffff || (earlier && total !== 32) ||
    !field(items[0], "task", "task", 4) || items[0].content !== "implementToVerify" ||
    !field(items[1], "decision", "decision", 3) || items[1].content !== decision ||
    (includeSummary && (!field(items[2], "summary", "summary", 2) || items[2].content !== "artifactPreserved"))) return false;
  for (let i = 0; i < recent; i++) {
    const item = items[i + base];
    if (!field(item, "recent" + (i + 1), "message", 1) || !/^reviewSent:[1-9]\d{0,5}$/.test(item.content)) return false;
  }
  for (let i = 0; i < omitted.length; i++) {
    const item = omitted[i];
    if (!exact(item, ["itemId", "reason", "originalBytes"]) || item.itemId !== "recent" + (recent + i + 1) ||
      item.reason !== "budget_exceeded" || !Number.isInteger(item.originalBytes) ||
      item.originalBytes < 12 || item.originalBytes > 17) return false;
  }
  if (preview.totalBytes > preview.budgetBytes || portableBytes(preview) !== preview.totalBytes) return false;
  if (!omitted.length) return true;
  // The first omitted count is unknown. A same-length ASCII value gives the
  // exact wire size including any change in the digit width of omittedCount.
  const next: PortableItem = { itemId: omitted[0].itemId, kind: "message", label: "internal", priority: 1,
    content: "reviewSent:" + "1".repeat(omitted[0].originalBytes - 11) };
  return portableBytes({ ...preview, selectedItems: [...items, next], omittedRanges: omitted.slice(1) }) > preview.budgetBytes;
}

export function readPortablePreview(response: OrchestrationResponse<unknown>, id: string, expected: PortableSelection,
  source: OrchestrationTask, target: OrchestrationTask, now: number): PortablePreview | null {
  const selection = portableSelection(source, target, expected.purpose, expected.fields, expected.portable);
  const p = response?.result;
  if (!selection || !sameSelection(expected, selection) || ![source.createdAtMs, source.updatedAtMs, now].every(Number.isSafeInteger) ||
    source.createdAtMs < 0 || source.updatedAtMs < source.createdAtMs || source.updatedAtMs > now ||
    !response || response.requestId !== id || response.ok !== true || response.error != null ||
    !exact(p, ["handoffId", "sourceTaskId", "sourceRevision", "targetThread", "targetAgent", "expiresAtMs",
      "previewHash", "selectedItems", "omittedRanges", "totalBytes", "budgetBytes", "deliveryState", "selection", "earlier"]) ||
    typeof p.handoffId !== "string" || !/^ho-[a-f0-9]{32}$/.test(p.handoffId) ||
    typeof p.previewHash !== "string" || !/^[0-9a-f]{64}$/.test(p.previewHash) ||
    p.sourceTaskId !== source.id || p.sourceRevision !== Number(source.revision) ||
    p.targetThread !== target.id || p.targetAgent !== target.agentId || !sameSelection(p.selection, selection) ||
    typeof p.expiresAtMs !== "number" || !Number.isSafeInteger(p.expiresAtMs) ||
    p.expiresAtMs <= now || p.expiresAtMs > now + 120_000 || p.deliveryState !== "awaiting_confirmation" ||
    p.budgetBytes !== selection.portable.budgetTokens || !Array.isArray(p.omittedRanges) ||
    !Array.isArray(p.selectedItems)) return null;
  const preview = p as PortablePreview;
  return validItems(preview, source) ? preview : null;
}
