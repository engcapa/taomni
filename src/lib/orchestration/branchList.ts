import { orchestrationRequest } from "./ipc";
import { fields } from "./workerOperation";

export const branchList = "git.list_branches";

export type BranchTarget = { runId: string; taskId: string; dispatchId: string };
type Entry = { name: string; current: boolean };
type Cursor = { offset: number; proof: string };
export type BranchPage = {
  entries: Entry[];
  total: number;
  review: string;
  next: Cursor | null;
};
type Reply = BranchTarget & BranchPage & { action: string; offset: number };

const secret = /(?:^|[^a-z0-9])(?:gh[pousr]_|github_pat_|sk-(?:proj-|ant-)?|xox[baprs]-|AKIA|ASIA)[a-z0-9_-]{8,}/i;
const confidential = /^(?:id_rsa|id_ecdsa|id_ed25519|credentials(?:\.json)?|authorized_keys|secrets\.json|kubeconfig|netrc|passwd|shadow)$|\.(?:pem|p12|pfx|key|jks|kdbx|env|keystore)$/i;
const privatePart = /^(?:secret|secrets|password|credential|credentials|cookie|bearer|token|vault)$/i;
const hash = (v: string) => typeof v === "string" && /^[0-9a-f]{64}$/.test(v);
const size = 16;

function safe(row: Entry) {
  if (!fields(row, 2) || typeof row.name !== "string" || typeof row.current !== "boolean") return false;
  const { name } = row;
  return name.length > 0 && name.length <= 256 && name.toLowerCase() !== "head" && !name.startsWith("-")
    && !name.includes("..") && !secret.test(name) && !/\beyJ[a-zA-Z0-9_-]{6,}\.[a-zA-Z0-9_-]{8,}\.[a-zA-Z0-9_-]{8,}/.test(name)
    && !name.split(/[./_-]/).some((part) => privatePart.test(part))
    && (row.current ? name.startsWith("taomni/") : !name.toLowerCase().startsWith("taomni/"))
    && name.split("/").length <= 16 && name.split("/").every((part) => /^[a-z0-9_-][a-z0-9._-]{0,127}$/i.test(part)
      && !part.endsWith(".") && !part.toLowerCase().endsWith(".lock") && !confidential.test(part));
}

export function parseBranches(raw: unknown, target: BranchTarget, previous?: BranchPage): BranchPage | null {
  const view = raw as Reply;
  const offset = previous?.next?.offset ?? 0;
  if (!fields(view, 9) || view.action !== branchList || view.runId !== target.runId
    || view.taskId !== target.taskId || view.dispatchId !== target.dispatchId
    || !hash(view.review) || !Number.isSafeInteger(view.total) || view.total < 1 || view.total > 1024
    || (previous && (!previous.next || previous.review !== view.review || previous.total !== view.total
      || offset !== previous.entries.length)) || view.offset !== offset || offset % size !== 0
    || offset >= view.total || !Array.isArray(view.entries)
    || view.entries.length !== Math.min(view.total - offset, size)) return null;
  const end = offset + view.entries.length;
  if (end === view.total ? view.next !== null
    : !view.next || !fields(view.next, 2) || view.next.offset !== end || !hash(view.next.proof)
      || view.next.proof === view.review || view.next.proof === previous?.next?.proof) return null;
  const entries = [...(previous?.entries ?? []), ...view.entries];
  const seen = new Set<string>();
  let latest = "";
  let current = 0;
  for (const item of entries) {
    if (!safe(item) || item.name <= latest || seen.has(item.name.toLowerCase())) return null;
    latest = item.name;
    seen.add(item.name.toLowerCase());
    if (item.current) current++;
  }
  if (current > 1 || (!view.next && current !== 1)) return null;
  return { entries, total: view.total, review: view.review, next: view.next };
}

export async function readBranches(target: BranchTarget, previous?: BranchPage) {
  if (previous && !previous.next) return null;
  const requestId = "branches-" + crypto.randomUUID();
  const result = await orchestrationRequest("domain.execute", {
    action: branchList, ...target, confirmed: true, ...(previous ? { cursor: previous.next } : {}),
  }, requestId);
  if (!fields(result, 4) || result.requestId !== requestId || result.ok !== true
    || typeof result.seq !== "string" || !/^[1-9]\d{0,19}$/.test(result.seq)
    || BigInt(result.seq) > 0xffffffffffffffffn) return null;
  return parseBranches(result.result, target, previous);
}
