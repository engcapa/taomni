// Renderer fixtures only. The Core task approval, lease and directory
// snapshot are checked independently by the Unix implementation.
import type { DirectoryChoice } from "../../lib/orchestration/directoryLimit";
import type { OrchestrationSubscriptionSnapshot } from "../../lib/orchestration/ipc";

type Owner = { generation: string };
interface Local {
  subscriptionId: string;
  revision: string;
  mode: "plan" | "restricted" | "withdrawn";
  at: number;
  receipt: string;
  path?: string;
  entries: number | null;
  pending?: { review: string; choice: string; deadline: number };
}

const samples = new WeakMap<Owner, Local>();
const option = () => new URLSearchParams(location.search).get("access");

export function subscribeDirectoryLimit(owner: Owner, snap: OrchestrationSubscriptionSnapshot) {
  const task = snap.tasks.find((item) => item.id === "T-141");
  if (!task || !task.requestedScope?.includes("fs.list") || !snap.capabilities) return;
  snap.capabilities.push("fs.limitListing");
  const sample: Local = samples.get(owner) ?? {
    subscriptionId: snap.subscriptionId, revision: task.revision, mode: "plan",
    at: Date.now() - 2000, receipt: "a".repeat(64), entries: null,
  };
  sample.subscriptionId = snap.subscriptionId;
  delete sample.pending;
  samples.set(owner, sample);
}

export function authorizeDirectoryFixture(owner: Owner | undefined, path: unknown) {
  if (!owner || !option()) return true;
  const item = samples.get(owner);
  return item?.mode === "plan" || (item?.mode === "restricted" && item.path === path);
}

// Each conflict occurs once in the explicit renderer sample. Subsequent
// manual reads return the ordinary, unchanged directory for recovery.
const conflicts = new WeakMap<Owner, "overlap" | "return" | "done">();
export function directoryPageFixture<T extends { name: string; kind: string }>(
  owner: Owner | undefined, entries: T[], offset: number,
) {
  const ordinary = {
    nextOffset: offset === 0 && entries.length > 32 ? 32 : null, entries: entries.slice(offset, offset + 32),
  };
  if (!owner || option() !== "continuity") return ordinary;
  const phase = conflicts.get(owner);
  if (!phase && offset === 32 && entries.length === 34) {
    conflicts.set(owner, "overlap");
    return { nextOffset: null, entries: entries.slice(31, 33) };
  }
  if (phase === "overlap" && offset === 32) conflicts.set(owner, "return");
  if (phase === "return" && offset === 0 && entries.length === 34) {
    conflicts.set(owner, "done");
    return { nextOffset: null, entries: ordinary.entries };
  }
  if (phase === "done" && samples.get(owner)?.mode === "restricted" && entries.length === 1) {
    conflicts.delete(owner);
    return { nextOffset: null, entries: [] };
  }
  return ordinary;
}

interface Envelope {
  type: "status" | "review" | "apply" | "dismiss";
  review: string;
  receipt: string;
  choice: DirectoryChoice;
  confirmed?: boolean;
}

export function directoryLimitFixture(args: Record<string, unknown>, owner: Owner) {
  const sample = samples.get(owner);
  const { directoryScope: command, ...target } = args.request as {
    generation: string; subscriptionId: string; runId: string; taskId: string; dispatchId: string;
    revision: string; directoryScope: Envelope;
  };
  if (!sample || !option() || target.generation !== owner.generation || target.revision !== sample.revision
    || target.subscriptionId !== sample.subscriptionId || target.runId !== "run-billing-1"
    || target.taskId !== "T-141" || target.dispatchId !== "disp-141") throw new Error();
  const { mode, receipt, pending } = sample;
  const canRestrict = mode === "plan" && option() !== "no-lease";
  if (command.type === "status") return {
    ...target, phase: "status", mode, canRestrict, receipt, recordedAtMs: sample.at, entries: sample.entries,
  };
  if (command.type === "dismiss") {
    if (!pending || pending.review !== command.review) throw new Error();
    delete sample.pending;
    return { ...target, phase: "dismissed", review: command.review };
  }
  if (mode === "withdrawn" || command.receipt !== receipt) throw new Error();
  const choice = command.choice;
  const entries = choice.type === "restrict" ? choice.entries.length : null;
  if (choice.type === "restrict") {
    if (!canRestrict || choice.cursor !== "c".repeat(64) || (choice.path !== "docs" && choice.path !== "empty")
      || (choice.path === "docs" && (entries !== 1 || choice.entries[0].name !== "report.md"
        || choice.entries[0].kind !== "regular-file")) || (choice.path === "empty" && entries !== 0)) throw new Error();
  }
  const base = { ...target, entries, action: choice.type, previous: receipt };
  const now = Date.now();
  if (command.type === "review") {
    const review = crypto.randomUUID().replaceAll("-", "").repeat(2);
    const deadline = now + 60000;
    sample.pending = { deadline, review, choice: JSON.stringify(choice) };
    return { ...base, phase: "review", review, expiresAtMs: deadline };
  }
  if (command.type !== "apply" || !pending || !command.confirmed || command.review !== pending.review
    || pending.deadline <= now || pending.choice !== JSON.stringify(choice)) throw new Error();
  delete sample.pending;
  if (option() === "replaced") throw new Error();
  sample.at = now;
  sample.mode = choice.type === "restrict" ? "restricted" : "withdrawn";
  sample.path = choice.type === "restrict" ? choice.path : undefined;
  sample.entries = entries;
  sample.receipt = (choice.type === "restrict" ? "b" : "e").repeat(64);
  if (option() === "lost") throw new Error();
  return { ...base, phase: "committed", review: command.review, recordedAtMs: now, receipt: sample.receipt };
}
