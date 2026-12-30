import { fields, operationApi, time, uuid, type OperationBinding } from "./workerOperation";
import { jobStates } from "./workspaceJob";
import { debugStep } from "./localPlan";

const api = operationApi("orchestration_workspace_job");
const operations = ["dap.start", "dap.breakpoints", "dap.variables", "dap.evaluate", "dap.step"];
const digest = (n: unknown) => typeof n === "string" && /^[0-9a-f]{64}$/.test(n);
const oid = (n: unknown) => typeof n === "string" && /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/.test(n);
const bound = (n: number, min: number, max: number) => Number.isSafeInteger(n) && n >= min && n <= max;
const variable = (v: unknown) => typeof v === "string" && /^[a-z][a-z0-9_]{0,30}$/.test(v);
export const disclosures = ["publicSource", "compileAndRun", "breakAndStep", "inspectLocals", "evaluateVariable", "releaseValues"] as const;
export type Consent = typeof disclosures[number];

export interface Audience extends OperationBinding {
  subscriptionId: string;
  runId: string;
  agentId: string;
}

export interface Question {
  relativePath: string;
  line: number;
  variable: string;
}
export interface Preview {
  source: { relativePath: string; base: string; head: string; sha256: string; bytes: number };
  line: number;
  nextLine: number;
  variable: string;
  localCount: number;
  operations: string[];
  debugger: string;
  language: string;
  timeoutMs: number;
  targetDigest: string;
}
export interface Offer {
  status: "review";
  review: string;
  agentId: string;
  runId: string;
  expiresAtMs: number;
  target: Preview;
}
export interface ExpectedStep {
  line: number;
  variable: string;
  targetDigest: string;
  operationId?: string;
  expiresAtMs?: number;
}
export interface Accepted {
  operationId: string;
  expiresAtMs: number;
  targetDigest: string;
}
export interface RecordRow {
  operationId: string;
  dispatchId: string;
  state: keyof typeof jobStates;
  startedAtMs: number;
  updatedAtMs: number;
  expiresAtMs: number;
}
export interface Sample {
  operationId: string;
  action: "dap.start";
  variable: string;
  line: number;
  nextLine: number;
  before: number;
  after: number;
}
type Live = Accepted & ({ state: "reading"; sample?: never } | { state: "ready"; sample: Sample });
export interface Page {
  status: "history";
  current: Live | null;
  items: RecordRow[];
}

export function validQuestion(q: Question) {
  const path = q.relativePath;
  if (typeof path !== "string" || path.length > 512 || !path.endsWith(".public.c")
    || !bound(q.line, 3, 126) || !variable(q.variable)) return false;
  const parts = path.split("/");
  return parts.length <= 16 && parts.every((piece) => /^[a-zA-Z0-9][a-zA-Z0-9._-]{0,119}$/.test(piece)
    && !piece.includes("..") && !piece.endsWith(".")
    && !["node_modules", "secrets", "target", "vendor"].includes(piece.toLowerCase()));
}

function binding(a: Audience): OperationBinding {
  if (!a.generation || !a.taskId || !a.subscriptionId || a.subscriptionId.length > 128
    || !a.runId || !a.agentId) throw new Error();
  return { generation: a.generation, taskId: a.taskId, dispatchId: a.dispatchId };
}

async function request<T>(a: Audience, command: { type: string; [key: string]: unknown }, size: number) {
  if (!a.dispatchId) throw new Error();
  const result = await api.request<T & { subscriptionId: string }>(binding(a), {
    type: "debugSample", sample: { subscriptionId: a.subscriptionId, command },
  }, size + 1);
  if (result.subscriptionId !== a.subscriptionId) throw new Error();
  return result;
}

// Each in-memory offer can be returned once by its exact reviewer. Do
// not persist the decision or reuse an old response after a lost write.
const reviews = new WeakMap<Offer, string>();
const snapshot = (a: Audience, offer: Offer) => JSON.stringify([a, offer]);

export async function inspectDebug(a: Audience, q: Question): Promise<Offer> {
  if (!validQuestion(q)) throw new Error();
  const { relativePath, line, variable } = q;
  const r = await request<Offer>(a, { type: "inspect", relativePath, line, variable }, 6);
  const target = r.target;
  const now = Date.now();
  if (r.status !== "review" || !uuid(r.review) || r.agentId !== a.agentId || r.runId !== a.runId
    || !time(r.expiresAtMs) || r.expiresAtMs <= now || r.expiresAtMs > now + 60_000
    || !fields(target, 10) || !fields(target.source, 5)
    || target.source.relativePath !== relativePath || !digest(target.source.sha256) || !digest(target.targetDigest)
    || !oid(target.source.base) || !oid(target.source.head) || target.source.base.length !== target.source.head.length
    || !bound(target.source.bytes, 1, 8192) || !bound(target.localCount, 1, 16)
    || target.line !== line || target.nextLine !== line + 1 || target.variable !== variable
    || target.debugger !== "gdb-15" || target.language !== "c17" || target.timeoutMs !== 30_000
    || JSON.stringify(target.operations) !== JSON.stringify(operations)) throw new Error();
  reviews.set(r, snapshot(a, r));
  return r;
}

export async function withdrawDebug(a: Audience, offer: Offer) {
  if (reviews.get(offer) !== snapshot(a, offer)) throw new Error();
  reviews.delete(offer);
  const r = await request<{ status: string; review: string }>(a, { type: "withdraw", review: offer.review }, 2);
  if (r.status !== "withdrawn" || r.review !== offer.review) throw new Error();
}

export async function startDebug(a: Audience, offer: Offer, agreed: readonly Consent[]): Promise<Accepted> {
  if (reviews.get(offer) !== snapshot(a, offer) || offer.expiresAtMs <= Date.now()
    || JSON.stringify(agreed) !== JSON.stringify(disclosures)) throw new Error();
  reviews.delete(offer);
  const target = offer.target;
  const r = await request<Accepted & { status: string; review: string }>(a, {
    type: "start", review: offer.review, targetDigest: target.targetDigest, sha256: target.source.sha256,
    line: target.line, variable: target.variable, publicSource: true, compileAndRun: true,
    breakAndStep: true, inspectLocals: true, evaluateVariable: true, releaseValues: true,
  }, 5);
  if (r.status !== "started" || r.review !== offer.review || !uuid(r.operationId)
    || r.targetDigest !== target.targetDigest || !time(r.expiresAtMs)
    || r.expiresAtMs <= Date.now() || r.expiresAtMs > Date.now() + 90_000) throw new Error();
  return { operationId: r.operationId, targetDigest: r.targetDigest, expiresAtMs: r.expiresAtMs };
}

function checkRows(rows: RecordRow[]) {
  if (!Array.isArray(rows) || rows.length > 20 || new Set(rows.map((v) => v.operationId)).size !== rows.length) return false;
  return rows.every((r, i) => fields(r, 6) && uuid(r.operationId) && typeof r.dispatchId === "string"
    && /^[A-Za-z0-9_.:-]{1,128}$/.test(r.dispatchId)
    && typeof r.state === "string" && Object.hasOwn(jobStates, r.state)
    && time(r.startedAtMs) && time(r.updatedAtMs) && time(r.expiresAtMs)
    && r.updatedAtMs >= r.startedAtMs && r.expiresAtMs > r.startedAtMs && r.expiresAtMs <= r.startedAtMs + 90_000
    && (!i || r.updatedAtMs <= rows[i - 1].updatedAtMs));
}

function validSample(v: Sample, id: string) {
  return fields(v, 7) && v.operationId === id && v.action === debugStep && variable(v.variable)
    && bound(v.line, 3, 126) && v.nextLine === v.line + 1
    && bound(v.before, -2147483648, 2147483647) && bound(v.after, -2147483648, 2147483647);
}

export async function readDebug(a: Audience, expected?: ExpectedStep): Promise<Page> {
  const r = await request<Page>(a, { type: "status" }, 3);
  if (r.status !== "history" || !checkRows(r.items)) throw new Error();
  const live = r.current;
  if (live !== null) {
    const state = live?.state;
    const entry = r.items.find((row) => row.operationId === live?.operationId);
    if (!entry || entry.dispatchId !== a.dispatchId || entry.state !== state || !digest(live.targetDigest)
      || entry.expiresAtMs !== live.expiresAtMs || live.expiresAtMs <= Date.now()
      || (expected && (expected.targetDigest !== live.targetDigest
        || (expected.operationId !== undefined && expected.operationId !== live.operationId)
        || (expected.expiresAtMs !== undefined && expected.expiresAtMs !== live.expiresAtMs)
        || (live.sample && (expected.line !== live.sample.line || expected.variable !== live.sample.variable))))
      || !(state === "reading" ? fields(live, 4) && !("sample" in live)
        : state === "ready" && fields(live, 5) && validSample(live.sample, live.operationId))) throw new Error();
  }
  return { status: "history", items: r.items, current: live };
}

export async function stopDebug(a: Audience, id: string) {
  if (!uuid(id)) throw new Error();
  const r = await request<{ status: string; operationId: string }>(a, { type: "stop", operationId: id }, 2);
  if (r.operationId !== id || (r.status !== "cancelling" && r.status !== "revoked")) throw new Error();
  return r.status;
}
