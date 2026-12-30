import type { OrchestrationApproval } from "../../lib/orchestration/ipc";

// Isolated renderer fixture. Never invokes the OS or edits PATH.
let installed = false;
export function resetCliFixture() {
  installed = false;
}

export function cliFixture({ action, revision }: Record<string, unknown>) {
  const expected = () => (installed ? "a" : "b").repeat(64);
  if (action !== "inspect") {
    if (revision !== expected() || action !== (installed ? "remove" : "install")) throw new Error("Stale review");
    installed = !installed;
  }
  return {
    compatibility: new URLSearchParams(window.location.search).get("cliBuild") === "unsupported" ? null : {
      ok: true, protocol: "taomni.orchestration.contract.v1",
      cliPairing: "pair:0.0.1:" + "b".repeat(64),
      os: "linux", architecture: "x86_64", agentLlm: true,
    },
    path: "/preview/app/taomni-cli", shim: "/preview/profile/cli-bin/taomni-cli",
    state: installed ? "installed" : "available", revision: expected(),
  };
}

export function localReceiptFixture({ generation, requestId }: Record<string, unknown>) {
  const state = requestId === "qa-recorded" ? "recorded" : requestId === "qa-waiting" ? "unresolved" : "unavailable";
  return { generation, requestId, state };
}

export function addDocumentReview(approvals: OrchestrationApproval[]) {
  const first = approvals[0];
  if (!first || approvals.some((item) => item.id === "qa-doc-review")) return;
  const target = "review/summary.md";
  approvals.push({
    ...first, id: "qa-doc-review", targetId: target, previewHash: "qa-doc-hash", createdAtMs: first.createdAtMs - 1,
    preview: { target, branch: first.preview.branch, summary: "Review proposed change", scope: "document.edit.once" },
  });
}
