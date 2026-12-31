// Synthetic metadata for browser rendering only. No picker, native file
// capability, extraction, Worker or real claim is provided by this module.
import { archiveDigest, archiveSubset, type Inventory } from "../../lib/orchestration/publicArchive";
import type { Audience, WorkbookRecord } from "../../lib/orchestration/publicWorkbook";

type Command = {
  type: string;
  review?: string;
  proposal?: string;
  memberNumbers: number[];
  confirmed?: boolean;
  acknowledgeRecipient?: boolean;
  acknowledgePublicNames?: boolean;
  operationId?: string;
  projectionDigest?: string;
};
interface Selection {
  context: string;
  sub: string;
  review: string;
  file: Inventory;
  proposal?: string;
  expires: number;
  proof?: string;
  close?: () => void;
  checks: number;
}
interface Session { pending?: Selection; rows: WorkbookRecord[] }
const sessions = new WeakMap<object, Map<string, Session>>();
const demo: Inventory = {
  name: "plan.zip", digest: "28eca5ff06db6e3ff3995290cd18054622fe729117764868d195ddc0439def45",
  bytes: 369, entries: [{ path: "README.md", bytes: 35 }, { path: "catalog.csv", bytes: 10 }, { path: "docs/status.json", bytes: 2 }],
};

function waitForDismissal(s: Selection) {
  return new Promise<void>((resolve) => {
    const timer = window.setTimeout(resolve, 8000);
    s.close = () => { window.clearTimeout(timer); resolve(); };
  });
}

export async function publicArchiveFixture(args: Record<string, unknown>, store: { generation: string }) {
  const query = new URLSearchParams(window.location.search);
  const { generation, taskId, dispatchId, subscriptionId, context, purpose, command: cmd } =
    args.request as Audience & { purpose: string; command: Command };
  if (query.get("fleetFixture") !== "public-archive" || purpose !== "publicArchive"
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
    if (query.has("archiveRevokeLost")) throw new Error();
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
    if (query.has("archiveCancel")) return { ...base, status: "cancelled" };
    const file = structuredClone(demo);
    if (query.has("archiveSplit")) file.entries = [{ path: "pass.md", bytes: 2 }, { path: "word.md", bytes: 2 }];
    if (query.has("archiveMany")) {
      file.entries = Array.from({ length: 64 }, (_, i) => ({ path: "file" + String(i + 1).padStart(2, "0") + ".md", bytes: 2 }));
      file.bytes = 6166;
    }
    if (query.has("archiveUnsafe")) file.entries[2].path = "../private";
    const selected: Selection = { context, sub: subscriptionId, review: crypto.randomUUID(), file, expires: now + 120000, checks: 0 };
    session.pending = selected;
    if (query.has("archivePicker")) await waitForDismissal(selected);
    if (session.pending !== selected) throw new Error();
    return { ...base, status: "chosen", review: selected.review, file: structuredClone(file), expiresAtMs: selected.expires };
  }
  if (!old || old.context !== context || old.sub !== subscriptionId || old.review !== cmd.review || old.expires <= now) throw new Error();
  const bound = { ...base, review: old.review };
  if (cmd.type === "reviewArchiveMembers" && !old.proposal) {
    if (query.has("archiveDelay")) await waitForDismissal(old);
    const entries = archiveSubset(old.file, cmd.memberNumbers);
    if (!entries || session.pending !== old) throw new Error();
    const proposal = old.proposal = crypto.randomUUID();
    const expiresAtMs = old.expires = Math.min(old.expires, Date.now() + (query.has("archiveShort") ? 4000 : 60000));
    const view = { ...bound, status: "archiveReview", runId: audience.runId, agentId: audience.agentId, proposal,
      expiresAtMs, file: structuredClone(old.file), memberNumbers: cmd.memberNumbers.slice(), entries: structuredClone(entries) };
    old.proof = await archiveDigest(audience, view);
    if (query.has("archiveCorrupt")) view.file.entries[1].bytes++;
    return view;
  }
  if ((cmd.proposal ?? null) !== (old.proposal ?? null)) throw new Error();
  if (cmd.type === "check") {
    if (old.proposal && ++old.checks > 1 && query.has("archiveChanged")) throw new Error();
    return { ...bound, status: "current", proposal: old.proposal ?? null, expiresAtMs: old.expires };
  }
  if (cmd.type !== "startArchiveMembers" || !cmd.confirmed || !cmd.acknowledgeRecipient || !cmd.acknowledgePublicNames
    || !old.proposal || !old.proof || old.proof !== cmd.projectionDigest) throw new Error();
  delete session.pending;
  const operationId = crypto.randomUUID();
  session.rows.unshift({ operationId, dispatchId, expiresAtMs: old.expires, startedAtMs: now, updatedAtMs: now,
    state: query.has("archiveConsumed") ? "consumed" : "ready" });
  session.rows = session.rows.slice(0, 20);
  if (query.has("archiveLost")) throw new Error();
  return { ...bound, status: "started", operationId, expiresAtMs: old.expires, proposal: old.proposal };
}
