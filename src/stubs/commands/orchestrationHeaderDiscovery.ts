// Browser fixture for the published src/example.cpp examples. No filesystem,
// worktree, broker or language process is accessed by the renderer fixture.
import { discoveryDigest, type DiscoveryReview, type DependencyPreview } from "../../lib/orchestration/headerDiscovery";
import { languageRecipes, rename, sameQuery } from "../../lib/orchestration/languageJob";
import type { OperationBinding } from "../../lib/orchestration/workerOperation";
import { renameExample, renameInputs } from "./orchestrationHeaderRename";
import { publicHeaderExample } from "./orchestrationHeader";
import { publicHeadersExample } from "./orchestrationHeaders";

interface DemoCommand {
  type: string;
  discovery?: {
    previewOnly?: boolean;
    subscriptionId: string;
    command: {
      type: string; review?: string; indexDigest?: string; limit?: number;
      ordinal?: number; name?: string; parent?: number; relativePath?: string; recipe?: string;
      query?: DependencyPreview["query"]; publicSource?: boolean; publicHeader?: boolean; confirmedIndex?: boolean;
    };
  };
}
const states = new WeakMap<object, Map<string, DiscoveryReview>>();
const tree = [
  { name: "bridge.hpp", ordinal: 1, parent: 0, bytes: 72, sha256: "56022b74dfb906a739033934d48c6aae31ae4cffb06fb842f778d1c8b18f3727" },
  { name: "math.hpp", ordinal: 2, parent: 1, bytes: 46, sha256: "24ddf2b4c6ac67ba9c4dbed421e361e256d72d91b040ab219c89efb5c81e66de" },
];
const single = [{ name: "math.hpp", ordinal: 1, parent: 0, bytes: 46, sha256: "e".repeat(64) }];

export async function discoverExample(state: object, binding: OperationBinding, request: DemoCommand) {
  const flags = new URLSearchParams(window.location.search);
  const definition = binding.taskId === "T-143" && binding.dispatchId === "disp-143";
  const renaming = binding.taskId === "T-141" && binding.dispatchId === "disp-141";
  const required = renaming ? ["renameHeaders", "discoverRename"] : ["header", "headers", "discover"];
  if (!request.discovery?.subscriptionId || flags.get("fleetFixture") !== "language-job"
    || !required.every((flag) => flags.get(flag) === "1")
    || (renaming ? request.discovery.previewOnly !== true : Object.hasOwn(request.discovery, "previewOnly"))
    || (!renaming && !definition && !(binding.taskId === "T-142" && binding.dispatchId === "disp-142"))) throw new Error();
  const { command: cmd, subscriptionId } = request.discovery;
  const action = renaming ? rename : definition ? "lsp.definition" : "lsp.references";
  const recipe = languageRecipes.find((r) => r.action === action)!;
  const query = { identifier: "total", dryRun: renaming, position: { line: 1, character: 20 },
    ...(renaming ? { replacement: "amount" } : {}) };
  const now = Date.now();
  const records = states.get(state) ?? new Map<string, DiscoveryReview>();
  states.set(state, records);
  const key = JSON.stringify(binding);
  const previous = records.get(key);
  const path = "src/example.cpp";
  let limit: number;
  let deadline: number;
  let count: number;
  if (cmd.type === "begin") {
    if (previous && previous.expiresAtMs > now) throw new Error();
    if (!cmd.publicSource || cmd.relativePath !== path || cmd.recipe !== recipe.recipe || !sameQuery(action, query, cmd.query)
      || !cmd.limit || !Number.isInteger(cmd.limit) || cmd.limit < 1 || cmd.limit > 8) throw new Error();
    limit = cmd.limit;
    deadline = now + 180000;
    count = 0;
  } else {
    if (!previous || previous.subscriptionId !== subscriptionId || previous.review !== cmd.review
      || previous.target.discovery.indexDigest !== cmd.indexDigest || previous.expiresAtMs <= now) throw new Error();
    const index = previous.target.discovery;
    records.delete(key);
    if (cmd.type === "discard") return { ...binding, subscriptionId, status: "discarded", review: cmd.review };
    if (cmd.type === "finish" && !index.next && cmd.confirmedIndex) {
      if (flags.has("replacedIndex")) throw new Error();
      const common = { type: "inspect", recipe: recipe.recipe, relativePath: path, query };
      if (renaming) return renameExample(state, binding, { type: "publicRename", previewOnly: true,
        preview: { subscriptionId, command: { ...common, headerNames: index.reviewed.map((m) => m.name) } } });
      return definition ? publicHeaderExample(state, binding, { type: "publicHeader",
        pair: { subscriptionId, command: { ...common, headerName: index.reviewed[0].name } } })
        : publicHeadersExample(state, binding, { type: "publicHeaders",
          set: { subscriptionId, command: { ...common, headerNames: index.reviewed.map((m) => m.name) } } });
    }
    if (cmd.type !== "read" || !cmd.publicHeader || !index.next || cmd.parent !== index.next.parent
      || cmd.ordinal !== index.next.ordinal || cmd.name !== index.next.name || flags.has("changedIndex")) throw new Error();
    limit = index.limit;
    deadline = index.deadline;
    count = index.reviewed.length + 1;
  }
  const entry = renaming ? renameInputs(flags.has("singleRename")) : undefined;
  const files = entry?.files ?? (definition ? single : tree);
  const next = files[count];
  if (next && count >= limit) throw new Error();
  const target: DependencyPreview = {
    ...structuredClone(recipe), query, head: "a".repeat(40), base: "b".repeat(40), relativePath: path,
    bytes: entry?.bytes ?? (definition ? 61 : 63), timeoutMs: 30000,
    sha256: entry?.sha256 ?? (definition ? "d".repeat(64) : "be1050ea2257de0d4f6ef21b0b32a207d5cad860c895c7ded99b44767480fd2b"),
    discovery: { limit, deadline, reviewed: structuredClone(files.slice(0, count)), indexDigest: "",
      next: next ? { name: next.name, ordinal: next.ordinal, parent: next.parent } : null },
  };
  target.discovery.indexDigest = await discoveryDigest(subscriptionId, target);
  const row: DiscoveryReview = { ...binding, target, review: crypto.randomUUID(), subscriptionId, status: "dependencies",
    agentId: renaming ? "Claude Code" : definition ? "ACP · Gemini" : "Codex", runId: "run-billing-1", expiresAtMs: Math.min(deadline, now + 60000) };
  records.set(key, row);
  if (flags.has("lostIndex") && count) throw new Error();
  return structuredClone(row);
}
