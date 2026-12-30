// Browser-only state for the separate public DOCX plan. No filesystem,
// picker substitute in a native build, real Worker or real claim.
import { wordDigest, publicWordArea } from "../../lib/orchestration/publicWordTable";
import type { Audience, WorkbookRecord } from "../../lib/orchestration/publicWorkbook";
import type { Cell } from "../../lib/orchestration/localWorkbook";
import type { WordFile } from "../../lib/orchestration/localWordTable";

type Command = {
  type: string;
  review?: string;
  proposal?: string;
  table: number;
  range: string;
  confirmed?: boolean;
  acknowledgeRecipient?: boolean;
  acknowledgePublicTable?: boolean;
  operationId?: string;
  projectionDigest?: string;
};
interface Selection {
  context: string;
  sub: string;
  review: string;
  proposal?: string;
  expires: number;
  proof?: string;
  close?: () => void;
  checks: number;
}
interface Session { pending?: Selection; rows: WorkbookRecord[] }
const sessions = new WeakMap<object, Map<string, Session>>();
const file: WordFile = {
  name: "planning-notes.docx", digest: "35c10a4762e536a56fb0c6d031b28ab7a9698b24faaea65600bb83c0b622fef8",
  bytes: 37997, tables: [{ index: 1, rows: 2, columns: 2 }],
};
const contents: Record<string, string> = { A1: "Task", B1: "Status", A2: "Pilot", B2: "Ready" };

function waitForDismissal(s: Selection) {
  return new Promise<void>((resolve) => {
    const timer = window.setTimeout(resolve, 8000);
    s.close = () => { window.clearTimeout(timer); resolve(); };
  });
}

export async function publicWordFixture(args: Record<string, unknown>, store: { generation: string }) {
  const query = new URLSearchParams(window.location.search);
  const { generation, taskId, dispatchId, subscriptionId, context, purpose, command: cmd } =
    args.request as Audience & { purpose: string; command: Command };
  if (query.get("fleetFixture") !== "public-word-table" || purpose !== "publicWordTable"
    || !subscriptionId || generation !== store.generation || !dispatchId
    || !((taskId === "T-141" && dispatchId === "disp-141") || (taskId === "T-142" && dispatchId === "disp-142"))) throw new Error();
  const tasks = sessions.get(store) ?? new Map<string, Session>();
  sessions.set(store, tasks);
  const session: Session = tasks.get(taskId) ?? { rows: [] };
  tasks.set(taskId, session);
  const base = { generation, subscriptionId, taskId, dispatchId, context, purpose };
  const audience = { ...base, runId: "run-billing-1", agentId: taskId === "T-141" ? "Claude Code" : "Codex" };
  const now = Date.now();
  const old = session.pending;
  if (cmd.type === "history") {
    for (const item of session.rows) {
      if (item.state === "ready" && now >= item.expiresAtMs) {
        item.state = "expired";
        item.updatedAtMs = now;
      }
    }
    return { ...base, status: "history", items: structuredClone(session.rows) };
  }
  if (cmd.type === "cancel") {
    const row = session.rows.find((r) => r.operationId === cmd.operationId && r.state === "ready" && r.dispatchId === dispatchId);
    if (!row) throw new Error();
    row.state = "revoked";
    row.updatedAtMs = now;
    if (query.has("wordRevokeLost")) throw new Error();
    return { ...base, status: row.state, operationId: row.operationId };
  }
  if (cmd.type === "dismiss") {
    if (old && old.context === context && old.sub === subscriptionId && (!cmd.review || cmd.review === old.review)) {
      delete session.pending;
      old.close?.();
    }
    return { ...base, status: "dismissed", review: cmd.review ?? null };
  }
  if (cmd.type === "choose") {
    if (session.rows.some((r) => r.state === "ready")) throw new Error();
    if (query.has("wordCancel")) return { ...base, status: "cancelled" };
    const selected: Selection = { context, sub: subscriptionId, review: crypto.randomUUID(), expires: now + 120000, checks: 0 };
    session.pending = selected;
    if (query.has("wordPicker")) await waitForDismissal(selected);
    if (session.pending !== selected) throw new Error();
    return { ...base, status: "chosen", review: selected.review, file: structuredClone(file), expiresAtMs: selected.expires };
  }
  if (!old || old.context !== context || old.sub !== subscriptionId || old.review !== cmd.review || old.expires <= now) throw new Error();
  const bound = { ...base, review: old.review };
  if (cmd.type === "reviewPublicTable" && !old.proposal) {
    if (query.has("wordDelay")) await waitForDismissal(old);
    const table = file.tables[cmd.table - 1];
    const area = publicWordArea(cmd.range, table);
    if (!area || !table || session.pending !== old) throw new Error();
    const cells: Cell[] = area.addresses.map((address) => ({ address, kind: "text", value: contents[address] }));
    const proposal = old.proposal = crypto.randomUUID();
    const expiresAtMs = old.expires = Math.min(old.expires, Date.now() + (query.has("wordShort") ? 4000 : 60000));
    const view = { ...bound, status: "tableReview", runId: audience.runId, agentId: audience.agentId, proposal,
      expiresAtMs, file: structuredClone(file), table: { ...table }, range: cmd.range, cells };
    old.proof = await wordDigest(audience, view);
    if (query.has("wordCorrupt")) view.cells[0].address = "Z1";
    return view;
  }
  if ((cmd.proposal ?? null) !== (old.proposal ?? null)) throw new Error();
  if (cmd.type === "check") {
    if (old.proposal && ++old.checks > 1 && query.has("wordChanged")) throw new Error();
    return { ...bound, status: "current", proposal: old.proposal ?? null, expiresAtMs: old.expires };
  }
  if (cmd.type !== "startPublicTable" || !cmd.confirmed || !cmd.acknowledgeRecipient || !cmd.acknowledgePublicTable
    || !old.proposal || !old.proof || old.proof !== cmd.projectionDigest) throw new Error();
  delete session.pending;
  const operationId = crypto.randomUUID();
  session.rows.unshift({ operationId, dispatchId, expiresAtMs: old.expires, startedAtMs: now, updatedAtMs: now,
    state: query.has("wordConsumed") ? "consumed" : "ready" });
  session.rows = session.rows.slice(0, 20);
  if (query.has("wordLost")) throw new Error();
  return { ...bound, status: "started", operationId, expiresAtMs: old.expires, proposal: old.proposal };
}
