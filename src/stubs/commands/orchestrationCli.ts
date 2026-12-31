import type { OrchestrationApproval } from "../../lib/orchestration/ipc";

// Isolated renderer fixture. Never invokes the OS or edits PATH.
let installed = false;
let inspected = false;
export function resetCliFixture() {
  installed = false;
  inspected = false;
}

export function cliFixture({ action, revision }: Record<string, unknown>) {
  const expected = () => (installed ? "a" : "b").repeat(64);
  const params = new URLSearchParams(window.location.search);
  const readiness = params.get("cliReadiness");
  const build = params.get("cliBuild");
  const windows = build === "windows";
  const temporary = build === "macTemp";
  const mac = build === "macos" || temporary;
  const shim = windows ? "C:\\Preview\\profile\\cli-bin\\taomni-cli.cmd" : "/preview/profile/cli-bin/taomni-cli";
  if (action === "inspect" && !inspected && readiness
    && ["noExec", "access", "unsafe", "changed", "unknown", "stale", "windowsFile", "windowsFileStale", "macFile"].includes(readiness)) {
    inspected = true;
    installed = readiness === "stale" || readiness === "windowsFileStale";
    return {
      executionIssue: readiness === "windowsFileStale" ? "windowsFile" : installed ? "noExec" : readiness,
      path: null, compatibility: null, shim,
      state: installed ? "stale" : "missing", revision: expected(),
    };
  }
  const fingerprint = action === "fingerprint";
  if (fingerprint) {
    if (revision !== expected() || params.has("cliReplaced")) {
      throw new Error("Stale review");
    }
  } else if (action !== "inspect") {
    if (temporary || revision !== expected() || action !== (installed ? "remove" : "install")) throw new Error("Stale review");
    installed = !installed;
  }
  return {
    ...(fingerprint ? { artifact: { sha256: "f".repeat(64), bytes: 8192 } } : {}),
    compatibility: params.get("cliBuild") === "unsupported" ? null : {
      ok: true, protocol: "taomni.orchestration.contract.v1",
      cliPairing: "pair:0.0.1:" + "b".repeat(64),
      os: windows ? "windows" : mac ? "macos" : "linux",
      architecture: mac ? "aarch64" : "x86_64", agentLlm: !windows && !mac,
    },
    path: mac ? (temporary ? "/Volumes/Taomni" : "/Applications") + "/Taomni.app/Contents/MacOS/taomni-cli"
      : windows ? "C:\\Preview\\app\\taomni-cli.exe" : "/preview/app/taomni-cli", shim,
    state: temporary ? "temporary" : installed ? "installed" : "available", revision: expected(),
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
