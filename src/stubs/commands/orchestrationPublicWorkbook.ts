// Explicit renderer-only examples. No owner-private workbook state is shared.
import { workbookConsentDigest, type WorkbookRecord } from "../../lib/orchestration/publicWorkbook";
import { projection, sample } from "./orchestrationWorkbookSample";

interface Demo {
  context: string;
  subscriptionId: string;
  review: string;
  expires: number;
  projectionDigest?: string;
  proposal?: string;
  before?: number;
  release?: () => void;
}
interface Data { active?: Demo; history: WorkbookRecord[] }
const sessions = new WeakMap<object, Map<string, Data>>();

export async function publicWorkbookFixture(args: Record<string, unknown>, state: { generation: string }) {
  const query = new URLSearchParams(window.location.search);
  const { generation, taskId, dispatchId, context, subscriptionId, command: cmd } = args.request as {
    generation: string; taskId: string; dispatchId: string; context: string; subscriptionId: string;
    command: { type: string; review?: string; proposal?: string; operationId?: string; sheet: number; range: string;
      projectionDigest?: string; confirmed?: boolean; acknowledgePublicWorkbook?: boolean };
  };
  if (query.get("fleetFixture") !== "public-workbook" || generation !== state.generation || !subscriptionId
    || !((taskId === "T-141" && dispatchId === "disp-141") || (taskId === "T-142" && dispatchId === "disp-142"))) throw new Error();
  const map = sessions.get(state) ?? new Map<string, Data>();
  sessions.set(state, map);
  const saved: Data = map.get(taskId) ?? { history: [] };
  map.set(taskId, saved);
  const current = saved.active;
  const base = { generation, taskId, dispatchId };
  const now = Date.now();
  if (cmd.type === "history") return { ...base, status: "history", items: structuredClone(saved.history) };
  if (cmd.type === "cancel") {
    const row = saved.history.find((item) => item.operationId === cmd.operationId && item.state === "ready");
    if (!row) throw new Error();
    row.state = "revoked";
    row.updatedAtMs = now;
    return { ...base, status: row.state, operationId: row.operationId };
  }
  if (cmd.type === "dismiss") {
    if (current?.context === context && current.subscriptionId === subscriptionId && (!cmd.review || cmd.review === current.review)) {
      delete saved.active;
      current.release?.();
    }
    return { status: "dismissed", context };
  }
  if (cmd.type === "choose") {
    if (query.has("publicCancel")) return { ...base, context, status: "cancelled" };
    const review = crypto.randomUUID();
    const expiresAtMs = now + 120000;
    saved.active = { review, context, subscriptionId, expires: expiresAtMs };
    return { ...base, context, review, file: structuredClone(sample), status: "chosen", expiresAtMs };
  }
  if (!current || context !== current.context || cmd.review !== current.review
    || current.subscriptionId !== subscriptionId || (current.before ?? current.expires) <= now) throw new Error();
  const bound = { ...base, context, review: current.review };
  if (cmd.type === "review" && !current.proposal) {
    if (query.has("publicDelayed")) {
      await new Promise<void>((resolve) => {
        const timer = window.setTimeout(resolve, 8000);
        current.release = () => { window.clearTimeout(timer); resolve(); };
      });
    }
    const sheet = sample.sheets[cmd.sheet - 1];
    if (!sheet || saved.active !== current) throw new Error();
    const cells = projection(cmd.sheet, cmd.range);
    if (query.has("publicSplit") && cmd.sheet === 1 && cmd.range === "A1:B3") {
      // A typed, correctly addressed preview with a label down column A.
      cells[0].value = "Ac";
      cells[2].value = "cess";
      cells[4].value = "Key";
    }
    const proposal = current.proposal = crypto.randomUUID();
    current.before = Math.min(current.expires, Date.now() + 60000);
    const reply = { ...bound, proposal, status: "review", file: structuredClone(sample), sheet, range: cmd.range, cells,
      runId: "run-billing-1", agentId: taskId === "T-141" ? "Claude Code" : "Codex", expiresAtMs: current.before };
    current.projectionDigest = await workbookConsentDigest(base, reply);
    return reply;
  }
  if ((cmd.proposal ?? null) !== (current.proposal ?? null)) throw new Error();
  if (cmd.type === "check") return { ...bound, proposal: current.proposal ?? null, status: "current",
    expiresAtMs: current.before ?? current.expires };
  if (cmd.type !== "start" || !cmd.projectionDigest || cmd.projectionDigest !== current.projectionDigest
    || !cmd.confirmed || !cmd.acknowledgePublicWorkbook || !current.proposal) throw new Error();
  delete saved.active;
  if (query.has("publicChanged")) throw new Error();
  const operationId = crypto.randomUUID();
  const expiresAtMs = Math.min(current.expires, now + 90000);
  saved.history.unshift({ operationId, dispatchId, startedAtMs: now, updatedAtMs: now, expiresAtMs,
    state: query.has("publicClaimed") ? "consumed" : "ready" });
  saved.history = saved.history.slice(0, 20);
  if (query.has("publicLost")) throw new Error();
  return { ...bound, proposal: current.proposal, status: "started", operationId, expiresAtMs };
}
