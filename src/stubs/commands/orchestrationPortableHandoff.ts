// Renderer rehearsal only. No database, model, network or mailbox consumer.
import { portableBytes, type PortableItem, type PortablePreview, type PortableSelection } from "../../lib/orchestration/portableHandoff";
import type { StubState } from "./orchestrationSeed";

export function portableFixture(state: Pick<StubState, "tasks" | "fixtureApplied"> & Partial<Pick<StubState, "runs">>) {
  if (state.fixtureApplied === "portable-handoff") return;
  state.fixtureApplied = "portable-handoff";
  const gemini = new URLSearchParams(location.search).get("portableSource") === "gemini";
  const lead = gemini ? "ACP · Gemini" : "Claude Code";
  const run = state.runs?.find((item) => item.id === "run-checkout-2");
  if (run) run.leadAgent = lead;
  const requestedScope = gemini ? ["worktree:read"] : ["worktree:read", "worktree:write"];
  state.tasks = state.tasks.map((task) => {
    if (task.runId !== "run-checkout-2") return task;
    const base = { ...task, requestedScope: [...requestedScope], handoffSource: true, dispatchState: null,
      activeDispatchId: null, failureReason: null, slotHeld: false, state: "completed" as const, uiKind: "done" as const,
      agentId: lead, summary: "Example private stage notes" };
    if (task.id === "T-146") return { ...base, title: "Inspect checkout scope" };
    if (task.id === "T-145") return { ...base, title: "Implement checkout review", dependsOn: ["T-146"] };
    return { ...base, title: "Verify checkout changes", agentId: "Codex", state: "running", uiKind: "work",
      attemptCount: 1, slotHeld: true, dispatchState: "active", activeDispatchId: "disp-147", handoffTarget: true,
      dependsOn: ["T-145"] };
  });
}

export function portableExample(selection: PortableSelection, token: string, write: boolean): PortablePreview {
  const { budgetTokens, includeSummary, includeRecent } = selection.portable;
  const items: PortableItem[] = [
    { itemId: "task", kind: "task", label: "internal", content: "implementToVerify", priority: 4 },
    { itemId: "decision", kind: "decision", label: "internal", content: write ? "planChangeApproved" : "planReadApproved", priority: 3 },
  ];
  if (includeSummary) items.push({ itemId: "summary", kind: "summary", label: "internal", content: "artifactPreserved", priority: 2 });
  const preview: PortablePreview = {
    handoffId: "ho-" + token, selection, targetThread: selection.targetThread, targetAgent: "Codex",
    sourceRevision: Number(selection.sourceRevision), sourceTaskId: selection.sourceTaskId, previewHash: token.repeat(2),
    budgetBytes: budgetTokens, totalBytes: 0, omittedRanges: [], selectedItems: items,
    earlier: includeRecent ? 7 : 0, deliveryState: "awaiting_confirmation", expiresAtMs: Date.now() + 120000,
  };
  const encoder = new TextEncoder();
  if (includeRecent) {
    for (let i = 1; i <= 32; i++) {
      items.push({ itemId: "recent" + i, kind: "message", label: "internal", content: "reviewSent:" + (33 - i), priority: 1 });
    }
  }
  while (portableBytes(preview) > budgetTokens && items.at(-1)?.kind === "message") {
    const { itemId, content } = items.pop()!;
    preview.omittedRanges.unshift({ itemId, reason: "budget_exceeded", originalBytes: encoder.encode(content).length });
  }
  preview.totalBytes = portableBytes(preview);
  return preview;
}
