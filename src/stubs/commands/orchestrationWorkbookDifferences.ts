// Browser contract only. Keep this state separate from private selections,
// single-sheet approvals and the actual Worker transport.
import type { Audience, WorkbookRecord } from "../../lib/orchestration/publicWorkbook";
import { comparisonDigest, type Difference } from "../../lib/orchestration/workbookDifferences";
import { projection, sample } from "./orchestrationWorkbookSample";

interface Selection {
  subscriptionId: string;
  context: string;
  review: string;
  expires: number;
  proposal?: string;
  digest?: string;
  release?: () => void;
}
interface TaskState {
  active?: Selection;
  history: WorkbookRecord[];
}
interface Request {
  generation: string;
  taskId: string;
  dispatchId: string;
  context: string;
  subscriptionId: string;
  purpose: string;
  command: {
    type: string;
    review?: string;
    proposal?: string;
    operationId?: string;
    baseline: number;
    candidate: number;
    range: string;
    projectionDigest?: string;
    confirmed?: boolean;
    acknowledgeBaseline?: boolean;
    acknowledgeCandidate?: boolean;
    acknowledgeDifferences?: boolean;
  };
}
const sessions = new WeakMap<object, Map<string, TaskState>>();

function delay(target: Selection) {
  return new Promise<void>((resolve) => {
    const timer = window.setTimeout(resolve, 8000);
    target.release = () => { window.clearTimeout(timer); resolve(); };
  });
}

export async function workbookDifferenceFixture(args: Record<string, unknown>, state: { generation: string }) {
  const query = new URLSearchParams(window.location.search);
  const { generation, taskId, dispatchId, subscriptionId, context, purpose, command: cmd } = args.request as Request;
  if (query.get("fleetFixture") !== "workbook-differences" || generation !== state.generation || !subscriptionId
    || purpose !== "differences" || !((taskId === "T-141" && dispatchId === "disp-141")
      || (taskId === "T-142" && dispatchId === "disp-142"))) throw new Error();
  const now = Date.now();
  const map = sessions.get(state) ?? new Map<string, TaskState>();
  sessions.set(state, map);
  const saved: TaskState = map.get(taskId) ?? { history: [] };
  map.set(taskId, saved);
  const current = saved.active;
  const base = { generation, taskId, dispatchId, subscriptionId, context, purpose };
  const target: Audience = { ...base, runId: "run-billing-1", agentId: taskId === "T-141" ? "Claude Code" : "Codex" };
  if (cmd.type === "history") {
    for (const row of saved.history) {
      if (row.state === "ready" && row.expiresAtMs <= now) {
        row.state = "expired";
        row.updatedAtMs = now;
      }
    }
    return { ...base, status: "history", items: structuredClone(saved.history) };
  }
  if (cmd.type === "cancel") {
    const row = saved.history.find((item) => item.operationId === cmd.operationId
      && item.dispatchId === dispatchId && item.state === "ready");
    if (!row) throw new Error();
    row.state = "revoked";
    row.updatedAtMs = now;
    if (query.has("diffWithdrawLost")) throw new Error();
    return { ...base, status: row.state, operationId: row.operationId };
  }
  if (cmd.type === "dismiss") {
    if (current?.context === context && current.subscriptionId === subscriptionId
      && (!cmd.review || cmd.review === current.review)) {
      delete saved.active;
      current.release?.();
    }
    return { ...base, status: "dismissed", review: cmd.review ?? null };
  }
  if (cmd.type === "choose") {
    if (saved.history.some((row) => row.state === "ready")) throw new Error();
    if (query.has("diffCancel")) return { ...base, status: "cancelled" };
    const selection: Selection = { subscriptionId, context, review: crypto.randomUUID(), expires: now + 120000 };
    saved.active = selection;
    if (query.has("diffPicker")) await delay(selection);
    if (saved.active !== selection) throw new Error();
    return { ...base, status: "chosen", review: selection.review, file: structuredClone(sample), expiresAtMs: selection.expires };
  }
  if (!current || current.review !== cmd.review || current.context !== context
    || current.expires <= now || current.subscriptionId !== subscriptionId) throw new Error();
  const bound = { ...base, review: current.review };
  if (cmd.type === "compare" && !current.proposal) {
    if (query.has("diffDelay")) await delay(current);
    const baseline = sample.sheets[cmd.baseline - 1];
    const candidate = sample.sheets[cmd.candidate - 1];
    if (saved.active !== current || !baseline || !candidate || baseline === candidate) throw new Error();
    const before = projection(baseline.index, cmd.range);
    const after = projection(candidate.index, cmd.range);
    if (query.has("diffSplit") && cmd.range === "A1:B2") {
      // Neither side alone contains the label. It appears in column A
      // only when the baseline and candidate are read at each address.
      before[0].value = "Pa";
      after[0].value = "ss";
      before[2].value = "wo";
      after[2].value = "rd";
    }
    const differences: Difference[] = before.map((item, i) => ({
      address: item.address,
      change: item.kind === "blank" && after[i].kind !== "blank" ? "added"
        : item.kind !== "blank" && after[i].kind === "blank" ? "removed"
          : item.kind !== after[i].kind ? "typeChanged" : item.value !== after[i].value ? "valueChanged" : "same",
    }));
    const proposal = current.proposal = crypto.randomUUID();
    const expiresAtMs = current.expires = Math.min(Date.now() + 60000, current.expires);
    const reply = {
      ...bound, proposal, expiresAtMs, status: "comparison", file: structuredClone(sample), agentId: target.agentId, runId: target.runId,
      baseline: { ...baseline }, candidate: { ...candidate }, before, after, range: cmd.range, differences,
    };
    current.digest = await comparisonDigest(target, reply);
    if (query.has("diffCorrupt")) reply.differences.reverse();
    return reply;
  }
  if ((cmd.proposal ?? null) !== (current.proposal ?? null)) throw new Error();
  if (cmd.type === "check") {
    if (query.has("diffChanged") && current.proposal) throw new Error();
    return { ...bound, status: "current", proposal: current.proposal ?? null, expiresAtMs: current.expires };
  }
  if (cmd.type !== "startComparison" || !cmd.confirmed || !cmd.acknowledgeBaseline || !cmd.acknowledgeCandidate
    || !cmd.acknowledgeDifferences || !current.proposal || !cmd.projectionDigest
    || cmd.projectionDigest !== current.digest) throw new Error();
  delete saved.active;
  const operationId = crypto.randomUUID();
  const expiresAtMs = current.expires;
  saved.history.unshift({ operationId, dispatchId, startedAtMs: now, updatedAtMs: now, expiresAtMs,
    state: query.has("diffClaimed") ? "consumed" : "ready" });
  saved.history = saved.history.slice(0, 20);
  if (query.has("diffLost")) throw new Error();
  return { ...bound, status: "started", proposal: current.proposal, operationId, expiresAtMs };
}
