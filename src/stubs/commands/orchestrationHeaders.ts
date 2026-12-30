// Renderer-only exercise of the same published two-header example. No file
// discovery, language process, live authority or worker delivery occurs here.
import { headersDigest, proof, type HeadersPreview } from "../../lib/orchestration/languageHeaders";
import { languageRecipes, type LanguageQuery } from "../../lib/orchestration/languageJob";
import type { OperationBinding } from "../../lib/orchestration/workerOperation";
import { headerNavigationExample } from "./orchestrationHeaderNavigation";
import type { JobRecord } from "../../lib/orchestration/workspaceJob";

interface Demo {
  review?: string;
  subscriber?: string;
  expires?: number;
  target?: HeadersPreview;
  row?: JobRecord;
}

interface Request {
  type: string;
  operationId?: string;
  review?: string;
  set?: {
    subscriptionId: string;
    command: {
      type: string; operationId?: string; review?: string; manifestDigest?: string; reviewedHeaders?: unknown;
      recipe?: string; relativePath?: string; headerNames?: string[]; query?: LanguageQuery;
      confirmed?: boolean; publicSources?: boolean;
    };
  };
}

const states = new WeakMap<object, Map<string, Demo>>();
const range = (line: number, character: number) => ({ start: { line, character }, end: { line, character: character + 5 } });

export function publicHeadersExample(state: object, binding: OperationBinding, request: Request) {
  const flags = new URLSearchParams(window.location.search);
  if (flags.get("fleetFixture") !== "language-job" || flags.get("headers") !== "1") return;
  const definition = binding.taskId === "T-143" && binding.dispatchId === "disp-143";
  if (!definition && !(binding.taskId === "T-142" && binding.dispatchId === "disp-142")) return;
  const records = states.get(state) ?? new Map<string, Demo>();
  states.set(state, records);
  const key = JSON.stringify(binding);
  const demo: Demo = records.get(key) ?? {};
  records.set(key, demo);
  const action = definition ? "lsp.definition" : "lsp.references";
  const recipe = languageRecipes.find((r) => r.action === action)!;
  const now = Date.now();
  const { row } = demo;
  if (row?.state === "ready" && now >= row.expiresAtMs) {
    row.updatedAtMs = now;
    row.state = "expired";
  }
  if (request.type === "history" && row) return { ...binding, status: "history", items: [structuredClone(row)] };
  if (request.type === "dismiss" && demo.review && request.review === demo.review) {
    const review = demo.review;
    demo.review = undefined;
    demo.target = undefined;
    return { ...binding, status: "dismissed", review };
  }
  if (request.type === "cancel" && row && request.operationId === row.operationId && row.state === "ready") {
    row.updatedAtMs = now;
    row.state = "revoked";
    return { ...binding, status: "revoked", operationId: row.operationId };
  }
  if (request.type === "headerNavigation" && row?.state === "ready" && demo.target) {
    return headerNavigationExample(row, binding, demo.target, demo.subscriber, request);
  }
  if (request.type !== "publicHeaders") return;
  if (!request.set?.subscriptionId) throw new Error();
  const { subscriptionId, command } = request.set;
  const bound = { ...binding, subscriptionId };
  const { query } = command;
  if (command.type === "inspect" && command.recipe === recipe.recipe && command.relativePath === "src/example.cpp"
    && JSON.stringify(command.headerNames) === JSON.stringify(["bridge.hpp", "math.hpp"]) && query?.identifier === "total"
    && query.position.line === 1 && query.position.character === 20 && query.dryRun === false && row?.state !== "ready") {
    const review = crypto.randomUUID();
    const target: HeadersPreview = {
      ...structuredClone(recipe), query: structuredClone(query), relativePath: command.relativePath,
      head: "a".repeat(40), base: "b".repeat(40), timeoutMs: 30000,
      sha256: "be1050ea2257de0d4f6ef21b0b32a207d5cad860c895c7ded99b44767480fd2b", bytes: 63,
      headerSet: { manifestDigest: "", members: [
        { ordinal: 1, parent: 0, relativePath: "src/bridge.hpp", input: "/review/bridge.hpp", bytes: 72,
          sha256: "56022b74dfb906a739033934d48c6aae31ae4cffb06fb842f778d1c8b18f3727" },
        { ordinal: 2, parent: 1, relativePath: "src/math.hpp", input: "/review/math.hpp", bytes: 46,
          sha256: "24ddf2b4c6ac67ba9c4dbed421e361e256d72d91b040ab219c89efb5c81e66de" },
      ] },
    };
    return headersDigest(target).then((digest) => {
      target.headerSet.manifestDigest = flags.has("headersStale") ? "f".repeat(64) : digest;
      const expiresAtMs = now + 60000;
      Object.assign(demo, { review, subscriber: subscriptionId, target, expires: expiresAtMs });
      return { ...bound, status: "review", review, target: structuredClone(target), expiresAtMs,
        agentId: definition ? "ACP · Gemini" : "Codex", runId: "run-billing-1" };
    });
  }
  const { target, review } = demo;
  if (!target || subscriptionId !== demo.subscriber) throw new Error();
  if (command.type === "start" && review && command.review === review && command.confirmed && command.publicSources
    && JSON.stringify(command.reviewedHeaders) === JSON.stringify(target.headerSet.members.map(proof))
    && command.manifestDigest === target.headerSet.manifestDigest && now < (demo.expires ?? 0)) {
    const operationId = crypto.randomUUID();
    const expiresAtMs = now + 90000;
    demo.review = undefined;
    demo.row = { action, recipe: recipe.recipe, view: "publicHeaders", state: "ready", exitCode: 0,
      operationId, dispatchId: binding.dispatchId!, startedAtMs: now, updatedAtMs: now, expiresAtMs };
    if (flags.has("headersLost") || (!definition && flags.has("headersReferenceLost"))) throw new Error();
    return { ...bound, status: "started", view: "publicHeaders", operationId, review, expiresAtMs,
      manifestDigest: command.manifestDigest };
  }
  if (command.type === "locations" && row?.state === "ready" && row.operationId === command.operationId) {
    const headerDigests = target.headerSet.members.map((m) => m.sha256);
    if (flags.has("headersSwapped")) headerDigests.reverse();
    const result = { action, recipe: recipe.recipe, view: "publicHeaders", exitCode: 0, operationId: row.operationId,
      sha256: target.sha256, query: target.query, headerDigests, headerDefinition: { ordinal: 2, range: range(1, 11) },
      ...(definition ? {} : { references: { source: [range(1, 20), range(1, 30)], headers: [[range(2, 28)], []] } }),
      ...(flags.has("headersUnsafe") ? { uri: "file:///rejected" } : {}) };
    return { ...bound, status: "locations", operationId: row.operationId, expiresAtMs: row.expiresAtMs, result };
  }
  throw new Error();
}
