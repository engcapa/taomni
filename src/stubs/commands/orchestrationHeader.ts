import { headerDigest, type HeaderPreview } from "../../lib/orchestration/languageHeader";
import { languageRecipes, type LanguageQuery } from "../../lib/orchestration/languageJob";
import type { OperationBinding } from "../../lib/orchestration/workerOperation";
import { headerNavigationExample } from "./orchestrationHeaderNavigation";
import type { JobRecord } from "../../lib/orchestration/workspaceJob";

interface Demo {
  review?: string;
  subscriber?: string;
  expires?: number;
  target?: HeaderPreview;
  row?: JobRecord;
}

interface Command {
  type: string;
  operationId?: string;
  review?: string;
  pair?: {
    subscriptionId: string;
    command: {
      type: string; operationId?: string; review?: string; manifestDigest?: string;
      recipe?: string; relativePath?: string; headerName?: string; query?: LanguageQuery;
      confirmed?: boolean; publicSources?: boolean;
    };
  };
}

const states = new WeakMap<object, Map<string, Demo>>();
const range = (character: number) => ({ start: { line: 1, character }, end: { line: 1, character: character + 5 } });

export function publicHeaderExample(state: object, binding: OperationBinding, request: Command) {
  const flags = new URLSearchParams(window.location.search);
  if (flags.get("fleetFixture") !== "language-job" || flags.get("header") !== "1") return;
  const definition = binding.taskId === "T-143" && binding.dispatchId === "disp-143";
  if (!definition && !(binding.taskId === "T-142" && binding.dispatchId === "disp-142")) return;
  const records = states.get(state) ?? new Map<string, Demo>();
  states.set(state, records);
  const demo: Demo = records.get(binding.taskId) ?? {};
  records.set(binding.taskId, demo);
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
  if (request.type !== "publicHeader") return;
  if (!request.pair?.subscriptionId) throw new Error();
  const { subscriptionId, command } = request.pair;
  const bound = { ...binding, subscriptionId };
  const { query } = command;
  if (command.type === "inspect" && command.recipe === recipe.recipe && command.relativePath === "src/example.cpp"
    && command.headerName === "math.hpp" && query?.identifier === "total" && query.position.line === 1
    && query.position.character === 20 && query.dryRun === false && row?.state !== "ready") {
    const review = "11111111-aaaa-4111-8555-aaaf0a8d0076";
    const target: HeaderPreview = { ...structuredClone(recipe), query: structuredClone(query), relativePath: command.relativePath,
      head: "a".repeat(40), base: "b".repeat(40), sha256: "d".repeat(64), bytes: 61, timeoutMs: 30000,
      header: { relativePath: "src/math.hpp", input: "/review/math.hpp", bytes: 46, sha256: "e".repeat(64), manifestDigest: "" } };
    return headerDigest(target).then((digest) => {
      target.header.manifestDigest = flags.has("headerStale") ? "f".repeat(64) : digest;
      const expiresAtMs = now + 60000;
      Object.assign(demo, { review, subscriber: subscriptionId, target, expires: expiresAtMs });
      return { ...bound, status: "review", review, target: structuredClone(target), expiresAtMs,
        agentId: definition ? "ACP · Gemini" : "Codex", runId: "run-billing-1" };
    });
  }
  const { target, review } = demo;
  if (!target || subscriptionId !== demo.subscriber) throw new Error();
  if (command.type === "start" && review && command.review === review && command.confirmed && command.publicSources
    && command.manifestDigest === target.header.manifestDigest && now < (demo.expires ?? 0)) {
    const operationId = definition ? "ac90a730-89e4-4111-b3ef-c2287db48ff0" : "ac90a730-89e4-4111-b3ef-c2287db48ff1";
    const expiresAtMs = now + 90000;
    demo.review = undefined;
    demo.row = { action, recipe: recipe.recipe, view: "publicHeader", state: "ready", exitCode: 0,
      operationId, dispatchId: binding.dispatchId!, startedAtMs: now, updatedAtMs: now, expiresAtMs };
    if (flags.has("headerLost")) throw new Error();
    return { ...bound, status: "started", operationId, review, expiresAtMs, manifestDigest: command.manifestDigest };
  }
  if (command.type === "locations" && row?.state === "ready" && row.operationId === command.operationId) {
    const result = { action, recipe: recipe.recipe, view: "publicHeader", exitCode: 0, operationId: row.operationId,
      sha256: target.sha256, query: target.query, headerSha256: target.header.sha256, headerDefinition: range(11),
      ...(definition ? {} : { references: { source: [range(20), range(30)], header: [range(11)] } }),
      ...(flags.has("headerUnsafe") ? { uri: "file:///rejected" } : {}) };
    return { ...bound, status: "locations", operationId: row.operationId, expiresAtMs: row.expiresAtMs, result };
  }
  throw new Error();
}
