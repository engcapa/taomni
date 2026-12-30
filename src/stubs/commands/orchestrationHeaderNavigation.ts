// Synthetic display of the pre-existing public C++ examples only.
// This fixture never locates files or starts a language server.
import type { Selection } from "../../lib/orchestration/headerNavigation";
import type { HeaderPreview } from "../../lib/orchestration/languageHeader";
import type { HeadersPreview } from "../../lib/orchestration/languageHeaders";
import type { OperationBinding } from "../../lib/orchestration/workerOperation";
import type { JobRecord } from "../../lib/orchestration/workspaceJob";

interface Permit {
  proof: string;
  ticket: string;
  expiresAtMs: number;
  active: boolean;
  selection: string;
}

const grants = new WeakMap<JobRecord, Permit>();

function selected(target: HeaderPreview | HeadersPreview, row: JobRecord, choice: Selection) {
  const grouped = "headerSet" in target;
  const { kind, ordinal, occurrence, line, character } = choice;
  if (row.view !== choice.view || choice.identifier !== "total") throw new Error();
  const sha = ordinal === 0 ? target.sha256 : grouped ? target.headerSet.members[ordinal - 1]?.sha256 : target.header.sha256;
  if (!sha || sha !== choice.sha256) throw new Error();
  const definition = ordinal === (grouped ? 2 : 1) && line === 1 && character === 11;
  const reference = row.action === "lsp.references" && kind === "reference";
  if (definition && ((kind === "definition" && occurrence === 0) || (!grouped && reference && occurrence === 1))) {
    return { fileName: "math.hpp", text: "inline int total() { return 7; }" };
  }
  if (ordinal === 0 && line === 1 && ((kind === "origin" && !occurrence && character === 20)
    || (reference && ((occurrence === 1 && character === 20) || (occurrence === 2 && character === 30))))) {
    return { fileName: "example.cpp", text: "int main() { return total() + total(); }" };
  }
  if (reference && grouped && ordinal === 1 && occurrence === 1 && line === 2 && character === 28) {
    return { fileName: "bridge.hpp", text: "inline int step0() { return total(); }" };
  }
  throw new Error();
}

export async function headerNavigationExample(row: JobRecord, binding: OperationBinding,
  target: HeaderPreview | HeadersPreview, owner: string | undefined, input: unknown) {
  const options = new URLSearchParams(window.location.search);
  const { navigation } = input as { navigation: {
    operationId: string; subscriptionId: string;
    command: { type: string; ticket?: string; proof?: string; selection: Selection; publicLine?: boolean; ownerOnly?: boolean };
  } };
  const { subscriptionId, operationId, command } = navigation;
  const now = Date.now();
  if (options.get("navigate") !== "1" || !subscriptionId || subscriptionId !== owner
    || row.operationId !== operationId || row.state !== "ready" || row.expiresAtMs <= now) throw new Error();
  const base = { ...binding, subscriptionId, operationId };
  const prior = grants.get(row);
  if (command.type === "review") {
    if (prior?.active && prior.expiresAtMs > now) throw new Error();
    const { selection } = command;
    const { fileName, text } = selected(target, row, selection);
    const hash = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
    const proof = "7".repeat(64);
    const ticket = crypto.randomUUID();
    const expiresAtMs = Math.min(row.expiresAtMs, now + 20_000);
    grants.set(row, { proof, ticket, expiresAtMs, active: false, selection: JSON.stringify(selection) });
    return { ...base, ticket, proof, expiresAtMs, status: "review", target: {
      selection: structuredClone(selection), fileName, agentId: binding.taskId === "T-142" ? "Codex" : "ACP · Gemini",
      runId: "run-billing-1", manifestDigest: "headerSet" in target ? target.headerSet.manifestDigest : target.header.manifestDigest,
      lineSha256: Array.from(new Uint8Array(hash), (b) => b.toString(16).padStart(2, "0")).join(""),
    } };
  }
  if (!prior || prior.expiresAtMs <= now || command.ticket !== prior.ticket || command.proof !== prior.proof) throw new Error();
  if (command.type === "show" && !prior.active) {
    grants.delete(row);
    if (command.publicLine !== true || command.ownerOnly !== true || JSON.stringify(command.selection) !== prior.selection) throw new Error();
    const { text } = selected(target, row, command.selection);
    const ticket = crypto.randomUUID();
    const expiresAtMs = Math.min(row.expiresAtMs, now + 10_000);
    grants.set(row, { ...prior, ticket, expiresAtMs, active: true });
    if (options.has("lostLine")) throw new Error();
    return { ...base, ticket, expiresAtMs, proof: prior.proof, status: "visible",
      text: options.has("changedLine") ? text.replace("7", "8").replace("+", "-") : text };
  }
  const { ticket, proof, expiresAtMs } = prior;
  if (command.type === "dismiss") {
    grants.delete(row);
    return { ...base, ticket, proof, expiresAtMs, status: "dismissed" };
  }
  if (command.type === "current" && prior.active && !options.has("expiredLine")) {
    return { ...base, ticket, proof, expiresAtMs, status: "current" };
  }
  throw new Error();
}
