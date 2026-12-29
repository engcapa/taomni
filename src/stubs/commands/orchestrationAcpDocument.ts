// This browser-only example has no picker and never opens a local path.
import type { DocumentTarget } from "../../lib/orchestration/acpDocument";

const failed = new WeakSet<object>();

export function publicTextFixture(args: Record<string, unknown>, state: { generation: string }) {
  const { generation } = state;
  const q = new URLSearchParams(window.location.search);
  const r = args.request as DocumentTarget;
  const ref = q.get("fleetFixture") === "acp-macos" ? "e" : q.get("fleetFixture") === "acp-text" ? "d" : null;
  if (!ref || q.get("document") !== "1" || r.generation !== generation || r.peerRef !== ref.repeat(64)) {
    throw new Error("No offline text example");
  }
  if ("dismiss" in r) return { dismissed: true };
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
