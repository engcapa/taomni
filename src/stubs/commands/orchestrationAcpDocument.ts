// This browser-only example has no picker and never opens a local path.
import type { DocumentTarget } from "../../lib/orchestration/acpDocument";

const failed = new WeakSet<object>();

export function publicTextFixture(args: Record<string, unknown>, state: { generation: string }) {
  const { generation } = state;
  const q = new URLSearchParams(window.location.search);
  const r = args.request as DocumentTarget;
  const mac = q.get("fleetFixture") === "acp-macos";
  const linuxText = q.get("fleetFixture") === "acp-linux" && !q.has("workspace");
  const windows = q.get("fleetFixture") === "acp-text";
  const linuxWorkspace = q.get("fleetFixture") === "acp-linux-workspace" && q.get("workspace") === "1";
  const workspace = linuxWorkspace || ((mac || windows) && q.get("workspace") === "1");
  const ref = linuxWorkspace ? "4" : workspace ? (mac ? "8" : "9") : mac ? "e" : windows ? "d" : linuxText ? "3" : null;
  if (!ref || q.get("document") !== "1" || r.generation !== generation || r.peerRef !== ref.repeat(64)) {
    throw new Error("No offline text example");
  }
  if ("dismiss" in r) return { dismissed: true };
  if (workspace) {
    if (q.get("cancelPicker") === "1") return null;
    const now = Date.now();
    const entries = [
      { ordinal: 1, relative: "examples/public.txt", text: "Public sample for offline review.\n你好，示例文本。\n",
        bytes: 59, digest: "209ec296c6b2b3640ac5443ad8570935ec7d6415c12240d92c5b1da0d13cde87" },
      { ordinal: 2, relative: "examples/demo.rs", text: "fn greet() {}\n",
        bytes: 14, digest: "4277a9e22b2137428f95f8b17744faab0a98b023c8f52a7f37fe8094f4a7835e" },
    ];
    if (q.get("invalidPreview") === "first" && !failed.has(state)) {
      failed.add(state);
      entries[1].text = "malformed must stay hidden";
    }
    return { generation, runId: r.runId, taskId: r.taskId, peerRef: r.peerRef, review: crypto.randomUUID(),
      entries, bytes: 73, digest: "5d274ff0423ea0071f2a6d553f5ca39cb2b0665d36decfca1c85e17b6a3283d7",
      issuedAtMs: now, expiresAtMs: now + 120_000 };
  }
  if (q.get("invalidPreview") === "first" && !failed.has(state)) {
    failed.add(state);
    return { unverified: "unverified sample must stay hidden" };
  }
  const now = Date.now();
  return {
    generation, taskId: r.taskId, runId: r.runId, peerRef: r.peerRef, review: crypto.randomUUID(),
    relative: "examples/public.txt", text: "Public sample for offline review.\n你好，示例文本。\n", bytes: 59,
    digest: "209ec296c6b2b3640ac5443ad8570935ec7d6415c12240d92c5b1da0d13cde87",
    issuedAtMs: now, expiresAtMs: now + 120_000,
  };
}

export async function documentExampleReceipt(value: unknown) {
  if (!value) return {};
  const { entries, review } = value as { review?: string; entries?: unknown[] };
  if (!entries || !review) return { acpDocumentReviewed: true };
  const bytes = new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(review)));
  const reviewRef = Array.from(bytes, (n) => n.toString(16).padStart(2, "0")).join("");
  return { acpDocumentReviewed: true, acpWorkspaceReviewed: { files: entries.length, reviewRef } };
}
