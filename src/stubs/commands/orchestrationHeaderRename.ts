// Synthetic renderer path only. No language service or filesystem access.
import { proof, type HeadersPreview } from "../../lib/orchestration/languageHeaders";
import { renameDigest } from "../../lib/orchestration/languageHeaderRename";
import { languageRecipes, rename, type LanguageQuery } from "../../lib/orchestration/languageJob";
import type { OperationBinding } from "../../lib/orchestration/workerOperation";
import type { JobRecord } from "../../lib/orchestration/workspaceJob";

interface Request {
  type: string;
  operationId?: string;
  review?: string;
  previewOnly?: boolean;
  preview?: {
    subscriptionId: string;
    command: {
      type: string; operationId?: string; review?: string; manifestDigest?: string; reviewedHeaders?: unknown;
      recipe?: string; relativePath?: string; headerNames?: string[]; query?: LanguageQuery;
      confirmed?: boolean; publicSources?: boolean;
    };
  };
}

interface Demo {
  review?: string;
  subscriber?: string;
  expires?: number;
  target?: HeadersPreview;
  row?: JobRecord;
}

const states = new WeakMap<object, Map<string, Demo>>();
const range = (character: number) => ({ start: { line: 1, character }, end: { line: 1, character: character + 5 } });
const source = "be1050ea2257de0d4f6ef21b0b32a207d5cad860c895c7ded99b44767480fd2b";
const direct = "c64f665e8b7712802f3a9bf34db2c4b7396e3e72aa24862a9f3d9b757a8eae64";
const bridge = "f578379fadcab3760a33cb969a21fb7429d0b06d7eb05994f889965c55e05d68";
const math = "24ddf2b4c6ac67ba9c4dbed421e361e256d72d91b040ab219c89efb5c81e66de";
const changed = "7c56bc9e47497e99d849aab2008c6611420b6c8e8cc98cb8a9f949d2f49d8f62";
const changedDirect = "c07fce54a586070c94b82518a9b7189a1000dab200e7460b51698b14f69680bd";
const changedMath = "474595f1d4b739a4c738491f9f3e281bf1539be56c35a1fc23cebf5ec77724ac";

export function renameInputs(one: boolean) {
  return {
    sha256: one ? direct : source, bytes: one ? 61 : 63,
    files: [
      ...one ? [] : [{ name: "bridge.hpp", ordinal: 1, parent: 0, bytes: 33, sha256: bridge }],
      { name: "math.hpp", ordinal: one ? 1 : 2, parent: one ? 0 : 1, bytes: 46, sha256: math },
    ],
  };
}

export function renameExample(state: object, binding: OperationBinding, request: Request) {
  const flags = new URLSearchParams(window.location.search);
  if (flags.get("fleetFixture") !== "language-job" || flags.get("renameHeaders") !== "1"
    || binding.taskId !== "T-141" || binding.dispatchId !== "disp-141") return;
  const records = states.get(state) ?? new Map<string, Demo>();
  states.set(state, records);
  const key = JSON.stringify(binding);
  const demo: Demo = records.get(key) ?? {};
  records.set(key, demo);
  const now = Date.now();
  const { row } = demo;
  if (row?.state === "ready" && row.expiresAtMs <= now) {
    row.state = "expired";
    row.updatedAtMs = now;
    demo.target = undefined;
  }
  if (request.type === "history" && row) return { ...binding, status: "history", items: [structuredClone(row)] };
  if (request.type === "dismiss" && demo.review && request.review === demo.review) {
    const review = demo.review;
    demo.review = undefined;
    demo.target = undefined;
    return { ...binding, status: "dismissed", review };
  }
  if (request.type === "cancel" && row?.state === "ready" && request.operationId === row.operationId) {
    row.updatedAtMs = now;
    row.state = "revoked";
    demo.target = undefined;
    return { ...binding, status: "revoked", operationId: row.operationId };
  }
  if (request.type !== "publicRename") return;
  if (request.previewOnly !== true || !request.preview?.subscriptionId) throw new Error();
  const { command, subscriptionId } = request.preview;
  const { query } = command;
  const bound = { ...binding, subscriptionId };
  const recipe = languageRecipes.find((r) => r.action === rename)!;
  const names = JSON.stringify(command.headerNames);
  const pair = names === JSON.stringify(["math.hpp"]);
  if (command.type === "inspect" && command.recipe === recipe.recipe && command.relativePath === "src/example.cpp"
    && (pair || names === JSON.stringify(["bridge.hpp", "math.hpp"])) && query?.identifier === "total"
    && query.position.line === 1 && query.position.character === 20 && query.dryRun === true
    && query.replacement === "amount" && row?.state !== "ready") {
    const review = crypto.randomUUID();
    const entry = renameInputs(pair);
    const target: HeadersPreview = {
      ...structuredClone(recipe), query: structuredClone(query), relativePath: command.relativePath,
      head: "a".repeat(40), base: "b".repeat(40), timeoutMs: 30000,
      sha256: entry.sha256, bytes: entry.bytes,
      headerSet: { manifestDigest: "", members: entry.files.map(({ name, ...info }) => ({
        ...info, relativePath: "src/" + name, input: "/review/" + name,
      })) },
    };
    return renameDigest(target).then((digest) => {
      target.headerSet.manifestDigest = flags.has("renameStale") ? "f".repeat(64) : digest;
      const expiresAtMs = now + 60000;
      Object.assign(demo, { review, subscriber: subscriptionId, target, expires: expiresAtMs });
      return { ...bound, status: "review", review, target: structuredClone(target), expiresAtMs,
        agentId: "Claude Code", runId: "run-billing-1" };
    });
  }
  const { target, review } = demo;
  if (!target || subscriptionId !== demo.subscriber) throw new Error();
  if (command.type === "start" && review && command.review === review && command.confirmed && command.publicSources
    && JSON.stringify(command.reviewedHeaders) === JSON.stringify(target.headerSet.members.map(proof))
    && command.manifestDigest === target.headerSet.manifestDigest && now < (demo.expires ?? 0)) {
    demo.review = undefined;
    if (flags.has("renameChanged")) { demo.target = undefined; throw new Error(); }
    const operationId = crypto.randomUUID();
    const expiresAtMs = now + 90000;
    demo.row = { action: rename, recipe: recipe.recipe, view: "publicRename", state: "ready", exitCode: 0,
      operationId, dispatchId: binding.dispatchId, startedAtMs: now, updatedAtMs: now, expiresAtMs };
    if (flags.has("renameLost")) throw new Error();
    return { ...bound, status: "started", view: "publicRename", operationId, review, expiresAtMs,
      manifestDigest: command.manifestDigest };
  }
  if (command.type === "locations" && row?.state === "ready" && row.operationId === command.operationId) {
    const headerDigests = target.headerSet.members.map((m) => m.sha256);
    const one = headerDigests.length === 1;
    const candidateDigests = one ? [changedDirect, changedMath] : [changed, bridge, changedMath];
    if (flags.has("renamePartial") || (one && flags.has("renamePartialSingle"))) candidateDigests.pop();
    const result = { action: rename, recipe: recipe.recipe, view: "publicRename", exitCode: 0, operationId: row.operationId,
      sha256: target.sha256, query: target.query, headerDigests, headerDefinition: { ordinal: headerDigests.length, range: range(11) },
      changes: { source: [range(20), range(30)], headers: one ? [[range(11)]] : [[], [range(11)]] }, candidateDigests };
    return { ...bound, status: "locations", operationId: row.operationId, expiresAtMs: row.expiresAtMs, result };
  }
  throw new Error();
}
