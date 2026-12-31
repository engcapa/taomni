// Browser-only synthetic pairs. No paths or file system access.
import type { Comparison, FilePair, FilePairRequest } from "../../lib/orchestration/localFilePair";

interface Preview {
  file: FilePair;
  subscriptionId: string;
  decision?: string;
  phase: "choice" | "review" | "reading" | "ready" | "visible";
  resume?: () => void;
  checks: number;
}
const sessions = new WeakMap<object, Preview>();

export async function filePairFixture(args: Record<string, unknown>, store: { generation: string }) {
  const { kind, context, generation, subscriptionId, command } = args.request as FilePairRequest;
  const params = new URLSearchParams(window.location.search);
  if (kind !== "filePair" || !subscriptionId || generation !== store.generation
    || params.get("fleetFixture") !== "owner-file-pair") throw new Error();
  const current = sessions.get(store);
  if (command.type === "clear") {
    if (current?.file.context === context && current.subscriptionId === subscriptionId
      && (!command.review || command.review === current.file.review)) {
      sessions.delete(store);
      current.resume?.();
    }
    return { kind, context, cleared: true };
  }
  if (command.type === "choosePair") {
    if (params.has("filePairCancel")) return { kind, context, cancelled: true };
    const file: FilePair = {
      kind, context, review: crypto.randomUUID(), expiresAtMs: Date.now() + 120000,
      names: ["alpha.csv", "beta.csv"],
    };
    current?.resume?.();
    sessions.set(store, { file, subscriptionId, phase: "choice", checks: 0 });
    return file;
  }
  if (!current || current.file.context !== context || current.subscriptionId !== subscriptionId
    || current.file.review !== command.review || Date.now() >= current.file.expiresAtMs) throw new Error();
  const { review, expiresAtMs } = current.file;
  const bound = { kind, context, review, expiresAtMs };
  if (command.type === "checkPair") {
    if (!(["choice", "review", "visible"] as string[]).includes(current.phase)
      || command.decision !== (current.decision ?? null) || command.visible !== (current.phase === "visible")) throw new Error();
    if (current.phase === "visible" && params.has("filePairRevoke") && current.checks++ > 0) throw new Error();
    return { ...bound, decision: command.decision, visible: command.visible };
  }
  if (command.type === "reviewPair") {
    if (current.phase !== "choice") throw new Error();
    current.phase = "review";
    current.decision = crypto.randomUUID();
    return { ...current.file, decision: current.decision };
  }
  if (!current.decision || current.decision !== command.decision) throw new Error();
  const { decision } = current;
  if (command.type === "comparePair" && command.confirmed && command.privateOnly && current.phase === "review") {
    current.phase = "reading";
    if (params.has("holdFilePair")) {
      await new Promise<void>((resolve) => { current.resume = resolve; });
      if (sessions.get(store) !== current) throw new Error();
    }
    current.phase = "ready";
    return { ...bound, decision, ready: true };
  }
  if (command.type === "revealPair" && current.phase === "ready") {
    current.phase = "visible";
    if (params.has("filePairLost")) throw new Error();
    const comparison: Comparison = {
      files: [
        { name: "alpha.csv", sizeBytes: "11", modifiedAtMs: 1704067200000 },
        { name: "beta.csv", sizeBytes: "20", modifiedAtMs: 1704153600000 },
      ],
      differenceBytes: "9", larger: "second", later: "second",
    };
    if (params.has("filePairChanged")) comparison.files[1].name = "replacement.csv";
    return { ...bound, decision, comparison };
  }
  throw new Error();
}
